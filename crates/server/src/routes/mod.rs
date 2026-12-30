pub mod agents;
pub mod audit;
pub mod auth;
pub mod health;
pub mod organizations;
pub mod providers;

use axum::Router;
use axum::http::{HeaderValue, Method, header};
use axum::routing::{delete, get, post};
use tower_http::cors::{AllowOrigin, CorsLayer};
use tower_http::trace::TraceLayer;

use crate::state::AppState;

pub fn build_router(state: AppState) -> Router {
    let api = Router::new()
        .route("/health", get(health::health))
        .route("/auth/register", post(auth::register))
        .route("/auth/login", post(auth::login))
        .route("/auth/logout", post(auth::logout))
        .route("/auth/me", get(auth::me))
        .route("/organizations", get(organizations::list_organizations))
        .route(
            "/organizations/{organization_id}/members",
            get(organizations::list_members),
        )
        .route(
            "/organizations/{organization_id}/providers",
            get(providers::list_providers).post(providers::create_provider),
        )
        .route(
            "/organizations/{organization_id}/providers/{provider_id}",
            get(providers::get_provider)
                .patch(providers::update_provider)
                .delete(providers::delete_provider),
        )
        .route(
            "/organizations/{organization_id}/providers/{provider_id}/resources",
            get(providers::list_resources),
        )
        .route(
            "/organizations/{organization_id}/audit",
            get(audit::list_audit_events),
        )
        .route(
            "/organizations/{organization_id}/agents",
            get(agents::list_agents),
        )
        .route(
            "/organizations/{organization_id}/agents/enrollment-tokens",
            post(agents::create_enrollment_token),
        )
        .route(
            "/organizations/{organization_id}/agents/{agent_id}",
            delete(agents::delete_agent),
        )
        .route(
            "/organizations/{organization_id}/agents/{agent_id}/terminal",
            get(agents::connect_terminal),
        )
        .route("/agent/enroll", post(agents::enroll))
        .route("/agent/connect/{agent_id}", get(agents::connect_agent))
        .route("/agent/install.sh", get(agents::install_script))
        .route(
            "/agent/download/{target}",
            get(agents::download_agent_binary),
        )
        .with_state(state.clone());

    let mut router = Router::new()
        .nest("/api", api)
        .layer(TraceLayer::new_for_http());

    if !state.config.allowed_origins.is_empty() {
        let origins: Vec<HeaderValue> = state
            .config
            .allowed_origins
            .iter()
            .filter_map(|o| o.parse::<HeaderValue>().ok())
            .collect();
        let cors = CorsLayer::new()
            .allow_origin(AllowOrigin::list(origins))
            .allow_credentials(true)
            .allow_methods([
                Method::GET,
                Method::POST,
                Method::PATCH,
                Method::DELETE,
                Method::OPTIONS,
            ])
            .allow_headers([header::CONTENT_TYPE]);
        router = router.layer(cors);
    }

    router
}
