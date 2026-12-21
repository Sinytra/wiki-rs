use crate::auth::User;
use crate::error::{ApiError, ApiResult};
use crate::extractors::{Authenticated, UserProject, ValidJson, get_user_project_check};
use crate::state::AppState;
use axum::Json;
use axum::extract::{Query, State};
use sea_orm::{ActiveModelTrait, Set};
use serde::Deserialize;
use std::sync::Arc;
use tracing::error;
use wiki_db::entity::project;
use wiki_db::query;
use wiki_domain::access::ProjectMemberRole;
use wiki_domain::response::{
    DevProjectData, MessageResponse, ProjectCreatedResponse, UserProfile, UserProjectsResponse,
};
use wiki_domain::util::LogErr;
use wiki_domain::visibility::{ProjectFlags, ProjectStatus, ProjectVisibility};
use wiki_external::event_relay::{EventPayload, ProjectEvent};
use wiki_projects::access::Actor;
use wiki_projects::management::RegistrationInput;
use wiki_projects::{access, management};
use wiki_storage::error::StorageError;
use crate::extractors_ext::ExternalUserProject;

#[tracing::instrument(name = "Listing user projects", skip_all)]
pub async fn list_user_projects(
    State(state): State<AppState>,
    Authenticated(user): Authenticated,
) -> ApiResult<Json<UserProjectsResponse>> {
    let projects = query::user::get_user_projects(&state.db, &user.id).await?;

    let mut project_list = Vec::new();
    for p in &projects {
        let details = state
            .resolver
            .get_project_details(p, &Actor::from(&user))
            .await;
        project_list.push(details);
    }

    Ok(Json(UserProjectsResponse {
        profile: UserProfile::from(&user),
        projects: project_list,
    }))
}

#[tracing::instrument(name = "Getting project", skip_all)]
pub async fn get_project(
    State(state): State<AppState>,
    UserProject(record, user): UserProject,
) -> ApiResult<Json<DevProjectData>> {
    let details = state
        .resolver
        .get_project_details(&record, &Actor::from(&user))
        .await;
    Ok(Json(details))
}

#[tracing::instrument(name = "Creating project", skip_all, fields(body = ?body))]
pub async fn create(
    State(state): State<AppState>,
    Authenticated(user): Authenticated,
    ValidJson(body): ValidJson<RegistrationInput>,
) -> ApiResult<Json<ProjectCreatedResponse>> {
    if query::project::exists_for_repo(&state.db, &body.repo, &body.branch, &body.path).await? {
        return Err(ApiError::BadRequest("exists".into()));
    }

    let http = reqwest::Client::new();
    let validated = management::validate_project_data(
        &state.db,
        &state.deployments,
        &state.platforms,
        &http,
        body,
        &Actor::from(&user),
        false,
        state.local_env,
    )
    .await?;

    if query::project::exists_for_data(
        &state.db,
        &validated.project.id.clone().unwrap(),
        &validated
            .platforms
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect::<Vec<_>>(),
    )
    .await?
    {
        return Err(ApiError::BadRequest("exists".into()));
    }

    let mut active = validated.project;
    active.is_community = Set(false);
    active.visibility = Set(ProjectVisibility::Unlisted);
    active.flags = Set(ProjectFlags::UNPUBLISHED.bits());

    let record = query::project::create(&state.db, active).await?;

    if let Err(e) =
        access::assign_user_project(&state.db, &user.id, &record.id, ProjectMemberRole::Owner).await
    {
        error!("Failed to assign project to user: {e}");
        let _ = query::project::delete(&state.db, &record.id).await;
        return Err(ApiError::internal());
    }

    relay_project_event(&state, &record, &user, true);

    management::enqueue_deploy(
        Arc::clone(&state.deployments),
        record.clone(),
        Some(user.id),
    );

    Ok(Json(ProjectCreatedResponse {
        project: DevProjectData::from(&record),
        message: "Project registered successfully".to_owned(),
    }))
}

#[tracing::instrument(name = "Updating project source", skip_all, fields(body = ?body))]
pub async fn update_source(
    State(state): State<AppState>,
    Authenticated(user): Authenticated,
    ValidJson(body): ValidJson<RegistrationInput>,
) -> ApiResult<Json<ProjectCreatedResponse>> {
    let http = reqwest::Client::new();

    let validated = management::validate_project_data(
        &state.db,
        &state.deployments,
        &state.platforms,
        &http,
        body,
        &Actor::from(&user),
        true,
        state.local_env,
    )
    .await?;

    let project_id = validated.project.id.clone().unwrap();
    get_user_project_check(&state.db, &user.id, &project_id).await?;

    let record = validated.project.update(&state.db).await.map_err(|e| {
        error!("Failed to update project in database: {e}");
        ApiError::internal()
    })?;

    management::enqueue_deploy(
        Arc::clone(&state.deployments),
        record.clone(),
        Some(user.id),
    );

    Ok(Json(ProjectCreatedResponse {
        project: DevProjectData::from(&record),
        message: "Project updated successfully".to_owned(),
    }))
}

#[derive(Debug, Deserialize)]
pub struct ProjectUpdateInput {
    pub visibility: Option<ProjectVisibility>,
}

#[tracing::instrument(name = "Updating project", skip_all, fields(body = ?body))]
pub async fn update(
    State(state): State<AppState>,
    UserProject(record, user): UserProject,
    Json(body): Json<ProjectUpdateInput>,
) -> ApiResult<Json<MessageResponse>> {
    let level = access::get_user_access_level(&state.db, &record, &Actor::from(&user)).await?;
    if level != ProjectMemberRole::Owner {
        return Err(ApiError::Forbidden);
    }

    if body.visibility == Some(ProjectVisibility::Public)
        && record.visibility != ProjectVisibility::Public
    {
        management::verify_platforms_public(&state.platforms, &record.platforms.0, state.local_env)
            .await?;
    }

    query::project::update_visibility(&state.db, record, body.visibility).await?;

    Ok(Json(MessageResponse {
        message: "Project updated successfully".to_owned(),
    }))
}

#[tracing::instrument(name = "Removing project", skip_all)]
pub async fn remove(
    State(state): State<AppState>,
    UserProject(record, user): UserProject,
) -> ApiResult<Json<MessageResponse>> {
    let level = access::get_user_access_level(&state.db, &record, &Actor::from(&user)).await?;
    if level != ProjectMemberRole::Owner {
        return Err(ApiError::Forbidden);
    }

    query::project::delete(&state.db, &record.id)
        .await
        .map_err(|e| {
            error!("Failed to delete project: {e}");
            ApiError::Internal("internal".into())
        })?;
    state
        .resolver
        .remove_project(&record.id)
        .await
        .log_err("Failed to remove project");
    state.deployments.revalidate_project(&record.id, true).await;

    relay_project_event(&state, &record, &user, false);

    Ok(Json(MessageResponse {
        message: "Project deleted successfully".to_owned(),
    }))
}

#[derive(Debug, Deserialize)]
pub struct DeployParams {
    #[serde(default)]
    pub detach: bool,
}

#[tracing::instrument(name = "Deploying project", skip_all, fields(detach = params.detach))]
pub async fn deploy_project(
    State(state): State<AppState>,
    Query(params): Query<DeployParams>,
    ExternalUserProject(record, user): ExternalUserProject,
) -> ApiResult<Json<MessageResponse>> {
    let status = state.resolver.get_project_status(&record.id).await;
    if status == ProjectStatus::Loading {
        return Err(pending_deployment());
    }

    let task =
        management::enqueue_deploy(Arc::clone(&state.deployments), record, user.map(|u| u.id));
    if params.detach {
        return Ok(Json(MessageResponse {
            message: "Project deploy started successfully".to_owned(),
        }));
    }

    match task.await {
        Ok(Ok(())) => Ok(Json(MessageResponse {
            message: "Project deployed successfully".to_owned(),
        })),
        Ok(Err(StorageError::DeploymentInProgress)) => Err(pending_deployment()),
        Ok(Err(StorageError::Project { error, message })) => {
            Err(ApiError::Project { error, message })
        }
        Ok(Err(e)) => Err(ApiError::Internal(e.to_string())),
        Err(e) => Err(ApiError::Internal(format!("deployment task failed: {e}"))),
    }
}

fn pending_deployment() -> ApiError {
    ApiError::BadRequest("pending_deployment".into())
}

fn relay_project_event(state: &AppState, record: &project::Model, user: &User, created: bool) {
    if !state.events.is_enabled() {
        return;
    }

    let events = Arc::clone(&state.events);
    let info = ProjectEvent {
        id: record.id.clone(),
        name: record.name.clone(),
        project_type: record.r#type.as_ref().to_owned(),
        source_repo: record.source_repo.clone(),
        source_branch: record.source_branch.clone(),
        source_path: record.source_path.clone(),
        platforms: record.platforms.0.clone().into_iter().collect(),
        user: user.id.clone(),
        created_at: record.created_at.to_string(),
    };

    let payload = if created {
        EventPayload::ProjectCreated(info)
    } else {
        EventPayload::ProjectDeleted(info)
    };

    tokio::spawn(async move {
        events
            .send(payload)
            .await
            .log_err("Failed to relay project event");
    });
}
