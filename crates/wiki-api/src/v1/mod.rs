pub mod authors;
pub mod browse;
pub mod docs;
pub mod game;
pub mod integration;
pub mod moderation;
pub mod system;

use axum::Router;
use axum::middleware::from_fn_with_state;
use axum::routing::{delete, get, post, put};
use axum_login::login_required;

use crate::auth::AuthBackend;
use crate::middleware;
use crate::state::AppState;

pub fn router(state: AppState) -> Router<AppState> {
    Router::new()
        .merge(public_routes())
        .merge(protected_routes(state.clone()))
        .merge(client_user_routes())
        .merge(external_routes())
        .merge(client_admin_routes(state))
}

/// Require no form of auth whatsoever
fn public_routes() -> Router<AppState> {
    Router::new()
        .route("/docs/{project}/asset/{*path}", get(docs::asset))
        .route("/docs/{project}/asset-item/{*path}", get(docs::item_asset))
        .route(
            "/integration/projects",
            post(integration::available_projects),
        )
        .route(
            "/integration/projects/{project}/archive",
            get(integration::download_wiki),
        )
}

/// Require at least an API key
fn protected_routes(state: AppState) -> Router<AppState> {
    Router::new()
        .merge(api_routes())
        .merge(user_routes())
        .merge(admin_routes(state.clone()))
        .route_layer(from_fn_with_state(state, middleware::require_api_key))
}

/// Require an API key
fn api_routes() -> Router<AppState> {
    Router::new()
        // Browse
        .route("/browse", get(browse::browse))
        // Public project IDs
        .route("/projects", get(authors::public::list_projects))
        .route("/projects/bulk", post(authors::public::get_projects_bulk))
        // Docs
        .route("/docs/{project}", get(docs::project_info))
        .route("/docs/{project}/index", get(docs::index_page))
        .route("/docs/{project}/homepage", get(docs::homepage))
        .route("/docs/{project}/page/{*path}", get(docs::page))
        .route("/docs/{project}/tree", get(docs::tree))
        // Game content
        .route("/content/{project}", get(game::contents))
        .route(
            "/content/{project}/page/{ref}",
            get(game::project_content_page),
        )
        .route(
            "/content/{project}/page/{ref}/recipes",
            get(game::content_page_recipes),
        )
        .route(
            "/content/{project}/page/{ref}/usage",
            get(game::content_page_obtainable_items),
        )
        .route("/content/{project}/recipe/{recipe}", get(game::recipe))
        .route(
            "/content/{project}/recipe-type/{type}",
            get(game::recipe_type),
        )
        // System (locales is public)
        .route("/system/locales", get(system::get_locales))
}

/// Require GitHub token or an API key
fn external_routes() -> Router<AppState> {
    Router::new().route(
        "/dev/projects/{project}/deploy",
        post(authors::lifecycle::deploy_project),
    )
}

/// Require user session but no API key
/// These are called from the browser, hence the lack of API auth
fn client_user_routes() -> Router<AppState> {
    Router::new()
        .route("/dev/projects", post(authors::lifecycle::create))
        .route("/dev/projects", put(authors::lifecycle::update_source))
        .route(
            "/dev/deployments/events",
            get(authors::realtime::deployment_events),
        )
        .route_layer(login_required!(AuthBackend))
}

/// Require API key and user session
fn user_routes() -> Router<AppState> {
    Router::new()
        // Moderation (public)
        .route(
            "/moderation/report/{project}",
            post(moderation::submit_report),
        )
        // Lifecycle
        .route("/dev/projects", get(authors::lifecycle::list_user_projects))
        .route(
            "/dev/projects/{project}",
            get(authors::lifecycle::get_project),
        )
        .route("/dev/projects/{project}", put(authors::lifecycle::update))
        .route(
            "/dev/projects/{project}",
            delete(authors::lifecycle::remove),
        )
        // Management
        .route(
            "/dev/projects/{project}/members",
            get(authors::manage::list_members),
        )
        .route(
            "/dev/projects/{project}/members",
            post(authors::manage::add_member),
        )
        .route(
            "/dev/projects/{project}/members",
            delete(authors::manage::remove_member),
        )
        .route(
            "/dev/projects/{project}/flags/{flag}",
            delete(authors::manage::remove_flag),
        )
        .route(
            "/dev/projects/{project}/deployments",
            get(authors::manage::get_deployments),
        )
        // Deployments
        .route(
            "/dev/projects/{project}/deployments/{id}",
            get(authors::manage::get_deployment),
        )
        .route(
            "/dev/projects/{project}/deployments/{id}",
            delete(authors::manage::delete_deployment),
        )
        // Content
        .route(
            "/dev/projects/{project}/versions",
            get(authors::content::get_versions),
        )
        .route(
            "/dev/projects/{project}/content/pages",
            get(authors::content::get_content_pages),
        )
        .route(
            "/dev/projects/{project}/content/tags",
            get(authors::content::get_content_tags),
        )
        .route(
            "/dev/projects/{project}/content/tags/{*tag}",
            get(authors::content::get_tag_items),
        )
        .route(
            "/dev/projects/{project}/content/recipes",
            get(authors::content::get_recipes),
        )
        // Issues
        .route(
            "/dev/projects/{project}/issues",
            get(authors::manage::get_issues),
        )
        .route(
            "/dev/projects/{project}/issues",
            post(authors::manage::add_issue),
        )
        .route_layer(login_required!(AuthBackend))
}

/// Require admin user sessions
fn admin_routes(state: AppState) -> Router<AppState> {
    Router::new()
        // System (admin)
        .route("/system/info", get(system::get_system_info))
        .route("/system/imports", get(system::get_data_imports))
        .route("/system/migrations", get(system::available_migrations))
        .route("/system/migrate/{id}", post(system::run_migration))
        .route("/system/projects", get(system::list_all_projects))
        .route("/system/keys", get(system::get_access_keys))
        .route("/system/keys", post(system::create_access_key))
        .route("/system/keys/{id}", delete(system::delete_access_key))
        // Moderation (admin)
        .route("/moderation/reports", get(moderation::list_reports))
        .route("/moderation/reports/{id}", get(moderation::get_report))
        .route("/moderation/reports/{id}", post(moderation::rule_report))
        .route_layer(from_fn_with_state(state, middleware::require_admin))
        .route_layer(login_required!(AuthBackend))
}

/// Require admin user session but no API key
fn client_admin_routes(state: AppState) -> Router<AppState> {
    Router::new()
        .route("/system/import", post(system::import_data))
        .route_layer(from_fn_with_state(state, middleware::require_admin))
        .route_layer(login_required!(AuthBackend))
}
