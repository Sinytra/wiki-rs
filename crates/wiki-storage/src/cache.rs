use tracing::warn;
use wiki_domain::cache::MemoryCache;
use wiki_domain::project::ProjectOptions;

const KEY_PREFIX: &str = "pcache";

#[derive(Debug, Clone)]
pub struct ProjectCacheProvider {
    prefix: String,
}

impl ProjectCacheProvider {
    pub fn new(project_id: &str, options: &ProjectOptions) -> Self {
        Self {
            prefix: format!(
                "{KEY_PREFIX}:{project_id}:{:?}:{:?}",
                options.version().unwrap_or_default(),
                options.locale().unwrap_or_default()
            ),
        }
    }

    pub async fn clear_for_project(cache: &MemoryCache, project_id: &str) {
        let prefix = format!("{KEY_PREFIX}:{project_id}");
        if let Err(e) = cache.erase_all(&prefix).await {
            warn!("failed to clear project cache: {e}");
        }
    }

    pub fn cache_key(&self, base: &str) -> String {
        format!("{}:{base}", self.prefix)
    }

    pub fn cache_key_with(&self, base: &str, specifier: &str) -> String {
        format!("{}:{base}:{specifier}", self.prefix)
    }
}
