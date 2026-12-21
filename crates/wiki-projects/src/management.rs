use garde::Validate;
use sea_orm::{DatabaseConnection, Set};
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::task::JoinHandle;
use tracing::{debug, error, warn};
use url::Url;
use uuid::Uuid;

use wiki_db::entity::project;
use wiki_db::query;
use wiki_domain::error::{DomainError, DomainResult, ProjectError};
use wiki_domain::metadata::ProjectMetadata;
use wiki_external::curseforge;
use wiki_external::modrinth;
use wiki_external::platforms::{PlatformProject, Platforms};
use wiki_storage::deployment::DeploymentManager;
use wiki_storage::deployment::manager::PlatformVerifier;
use wiki_storage::error::{StorageError, StorageResult};
use async_trait::async_trait;

const ALLOWED_PROTOCOLS: &[&str] = &["http", "https"];

use crate::access::Actor;
use crate::source_url::SourceUrl;
pub use curseforge::PLATFORM as PLATFORM_CURSEFORGE;
pub use modrinth::PLATFORM as PLATFORM_MODRINTH;
use wiki_domain::content::ResourceLocation;
use wiki_domain::project::ProjectType;
use wiki_domain::util::LogErr;
use wiki_domain::visibility::{ProjectFlags, ProjectVisibility};

#[derive(Debug, Clone, Deserialize, Validate)]
pub struct RegistrationInput {
    #[garde(length(min = 1))]
    pub repo: String,

    #[garde(length(min = 1))]
    pub branch: String,

    #[garde(length(min = 1))]
    pub path: String,
}

#[derive(Debug)]
pub struct ValidatedProjectData {
    pub project: project::ActiveModel,
    pub platforms: HashMap<String, String>,
}

#[derive(Debug, Clone)]
pub struct ProjectCoords<'a> {
    id: &'a str,
    repo: &'a str,
    platform: &'a str,
    slug: &'a str,
}

pub fn process_platforms(
    metadata: &ProjectMetadata,
    platforms: &Platforms,
) -> HashMap<String, String> {
    let valid = platforms.available_platforms();
    let mut result = HashMap::new();

    if let Some(declared) = &metadata.platforms {
        for platform in &valid {
            if let Some(slug) = declared.get(*platform) {
                result.insert((*platform).to_owned(), slug.clone());
            }
        }
    }

    if let (Some(platform), Some(slug)) = (metadata.platform.as_deref(), metadata.slug.as_deref())
        && !result.contains_key(platform)
    {
        result.insert(platform.to_owned(), slug.to_owned());
    }

    result
}

async fn is_project_publicly_browsable(client: &reqwest::Client, repo: &str) -> bool {
    if !repo.starts_with("https://") {
        return false;
    }
    match client.get(repo).send().await {
        Ok(resp) => resp.status().is_success(),
        Err(e) => {
            warn!("Error checking public status of {repo}: {e}");
            false
        }
    }
}

fn is_owner(owners: &[String], username: &str) -> bool {
    let lower = username.to_lowercase();
    owners.iter().any(|o| o.to_lowercase() == lower)
}

async fn find_public_project(
    platforms: &Platforms,
    platform: &str,
    slug: &str,
    local_env: bool,
) -> DomainResult<PlatformProject> {
    if platform == curseforge::PLATFORM && !platforms.curseforge.is_available() {
        // TODO Use ProjectError
        return Err(DomainError::BadRequest("cf_unavailable".into()));
    }

    let project = platforms
        .get_project(platform, slug, false)
        .await
        .map_err(|e| DomainError::Internal(format!("platform lookup failed: {e}")))?
        .ok_or_else(|| DomainError::BadRequest("no_project".into()))?; // TODO ProjectError

    if !local_env && !project.is_public {
        return Err(DomainError::Project {
            error: ProjectError::PlatformProjectNotPublic,
            message: format!("Project '{slug}' is not publicly available on {platform}"),
        });
    }

    Ok(project)
}

pub async fn verify_platforms_public(
    platforms: &Platforms,
    slugs: &HashMap<String, String>,
    local_env: bool,
) -> DomainResult<()> {
    if local_env {
        return Ok(());
    }

    for (platform, slug) in slugs {
        find_public_project(platforms, platform, slug, local_env).await?;
    }
    Ok(())
}

pub async fn validate_platform(
    db: &DatabaseConnection,
    platforms: &Platforms,
    ProjectCoords {
        id,
        repo,
        platform,
        slug,
    }: ProjectCoords<'_>,
    check_existing: bool,
    modrinth_id: Option<&str>,
    local_env: bool,
) -> DomainResult<PlatformProject> {
    let platform_proj = find_public_project(platforms, platform, slug, local_env).await?;

    let mut skip_check = local_env;
    if !skip_check
        && check_existing
        && let Ok(existing) = query::project::find_by_id(db, id).await
        && existing.platforms.0.get(platform).map(String::as_str) == Some(slug)
    {
        skip_check = true;
    }

    if !skip_check {
        let verified = verify_project_access(
            platforms,
            platform,
            &platform_proj,
            modrinth_id,
            repo,
        )
        .await
        .inspect_err_log("failed to verify project access")
        .unwrap_or(false);
        if !verified {
            let can_verify_mr = platform == modrinth::PLATFORM && modrinth_id.is_none();
            return Err(DomainError::OwnershipUnverified {
                platform: platform.to_owned(),
                can_verify_mr,
            });
        }
    }

    Ok(platform_proj)
}

async fn verify_project_access(
    platforms: &Platforms,
    platform: &str,
    project: &PlatformProject,
    modrinth_user_id: Option<&str>,
    repo_url: &str,
) -> Result<bool, wiki_external::error::ExternalError> {
    if match_repo_source(repo_url, &project.source_url) {
        return Ok(true);
    }
    if platform == modrinth::PLATFORM {
        return platforms
            .modrinth
            .can_access_project(project, modrinth_user_id)
            .await;
    }
    Ok(false)
}

pub fn match_repo_source(repo_url: &str, source_url: &str) -> bool {
    match (SourceUrl::parse(repo_url), SourceUrl::parse(source_url)) {
        (Some(repo), Some(source)) => repo == source,
        _ => false,
    }
}

#[tracing::instrument(
    name = "Validating project data",
    err,
    skip(db, deployments, platforms, http)
)]
pub async fn validate_project_data(
    db: &DatabaseConnection,
    deployments: &DeploymentManager,
    platforms: &Platforms,
    http: &reqwest::Client,
    input: RegistrationInput,
    user: &Actor,
    check_existing: bool,
    local_env: bool,
) -> DomainResult<ValidatedProjectData> {
    let parsed = Url::parse(&input.repo).map_err(|e| {
        error!(
            "Invalid repository URL provided: {} Error: {}",
            input.repo, e
        );
        DomainError::Project {
            error: ProjectError::NoRepository,
            message: "Invalid repository URL".into(),
        }
    })?;
    if !local_env && !ALLOWED_PROTOCOLS.contains(&parsed.scheme()) {
        return Err(DomainError::Project {
            error: ProjectError::NoRepository,
            message: "Unsupported repository URL".into(),
        });
    }

    let temp_id = format!("_temp-{}", Uuid::new_v4().simple());
    let temp_record = project::Model {
        id: temp_id,
        name: String::new(),
        source_path: input.path.clone(),
        source_repo: input.repo.clone(),
        source_branch: input.branch.clone(),
        is_community: false,
        r#type: ProjectType::Mod,
        platforms: project::Platforms(HashMap::default()),
        search_vector: None,
        created_at: chrono::Utc::now().naive_utc(),
        is_public: false,
        modid: None,
        is_virtual: false,
        visibility: ProjectVisibility::Public,
        flags: ProjectFlags::empty().bits(),
    };

    let resolved = deployments.validate_temp_project(&temp_record).await?;

    if !local_env
        && !check_existing
        && let Some(owners) = &resolved.owners
        && !is_owner(owners, &user.username)
    {
        return Err(DomainError::Project {
            error: ProjectError::NotOwner,
            message: "User is missing from project owners".into(),
        });
    }

    let id = resolved.id.clone();
    if ResourceLocation::BUILTIN_NAMESPACES.contains(&id.as_str()) {
        return Err(DomainError::Project {
            error: ProjectError::IllegalId,
            message: "Project ID is unavailable".into(),
        });
    }

    let modid = resolved.modid.clone().unwrap_or_default();
    if !modid.is_empty() && (ResourceLocation::BUILTIN_NAMESPACES.contains(&modid.as_str())) {
        return Err(DomainError::Project {
            error: ProjectError::IllegalId,
            message: "Project mod ID is unavailable".into(),
        });
    }

    let platforms_map = process_platforms(&resolved, platforms);
    if platforms_map.is_empty() {
        return Err(DomainError::Project {
            error: ProjectError::NoPlatforms,
            message: "No hosting platforms specified".into(),
        });
    }

    let mut platform_projects: HashMap<String, PlatformProject> = HashMap::new();
    for (platform, slug) in &platforms_map {
        let coords: ProjectCoords = ProjectCoords {
            id: &id,
            repo: &input.repo,
            platform,
            slug,
        };

        let pp = validate_platform(
            db,
            platforms,
            coords,
            check_existing,
            user.modrinth_id.as_deref(),
            local_env,
        )
        .await?;
        platform_projects.insert(platform.clone(), pp);
    }

    let preferred = platform_projects
        .get(modrinth::PLATFORM)
        .or_else(|| platform_projects.values().next())
        .expect("non-empty platform_projects");

    let is_public = is_project_publicly_browsable(http, &input.repo).await;

    let mut active = project::ActiveModel {
        id: Set(id),
        name: Set(preferred.name.clone()),
        source_repo: Set(input.repo),
        source_branch: Set(input.branch),
        source_path: Set(input.path),
        r#type: Set(preferred.project_type),
        platforms: Set(project::Platforms(platforms_map.clone())),
        is_public: Set(is_public),
        ..Default::default()
    };
    if !modid.is_empty() {
        active.modid = Set(Some(modid));
    }

    Ok(ValidatedProjectData {
        project: active,
        platforms: platforms_map,
    })
}

pub struct DeploymentPlatformVerifier {
    db: DatabaseConnection,
    platforms: Arc<Platforms>,
    local_env: bool,
}

impl DeploymentPlatformVerifier {
    pub fn new(db: DatabaseConnection, platforms: Arc<Platforms>, local_env: bool) -> Self {
        Self {
            db,
            platforms,
            local_env,
        }
    }
}

#[async_trait]
impl PlatformVerifier for DeploymentPlatformVerifier {
    async fn verify_platforms(
        &self,
        record: &project::Model,
        platforms: &HashMap<String, String>,
        user_id: Option<&str>,
    ) -> StorageResult<()> {
        let modrinth_id = match user_id {
            Some(id) => query::user::find_by_id(&self.db, id)
                .await
                .inspect_err_log("failed to get deploying user")
                .ok()
                .and_then(|u| u.modrinth_id),
            None => None,
        };

        let available = self.platforms.available_platforms();
        for (platform, slug) in platforms {
            if !available.contains(&platform.as_str()) {
                return Err(StorageError::project(
                    ProjectError::MissingPlatformProject,
                    format!("Unsupported platform '{platform}'"),
                ));
            }

            let coords = ProjectCoords {
                id: &record.id,
                repo: &record.source_repo,
                platform,
                slug,
            };
            validate_platform(
                &self.db,
                &self.platforms,
                coords,
                true,
                modrinth_id.as_deref(),
                self.local_env,
            )
            .await
            .map_err(|err| match err {
                DomainError::OwnershipUnverified { platform, .. } => StorageError::project(
                    ProjectError::NotOwner,
                    format!("Failed to verify project ownership on {platform}"),
                ),
                // TODO Migrate cf_unavailable
                DomainError::BadRequest(code) if code == "cf_unavailable" => StorageError::project(
                    ProjectError::MissingPlatformProject,
                    "CurseForge is unavailable",
                ),
                DomainError::BadRequest(_) => StorageError::project(
                    ProjectError::MissingPlatformProject,
                    format!("Project '{slug}' not found on {platform}"),
                ),
                DomainError::Project { error, message } => StorageError::Project { error, message },
                other => StorageError::Internal(other.to_string()),
            })?;
        }

        Ok(())
    }
}

pub fn enqueue_deploy(
    deployments: Arc<DeploymentManager>,
    record: project::Model,
    user_id: Option<String>,
) -> JoinHandle<StorageResult<()>> {
    tokio::spawn(async move {
        debug!(
            "Deploying project '{}' from branch '{}'",
            record.id, record.source_branch
        );
        let result = deployments.deploy(&record, user_id.as_deref()).await;
        match &result {
            Ok(()) => debug!("Project '{}' deployed successfully", record.id),
            Err(e) => error!(
                "Encountered error while deploying project '{}': {e}",
                record.id
            ),
        }
        result
    })
}
