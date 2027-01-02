pub mod agents;
pub mod audit;
pub mod auth;
pub mod auth_email;
pub mod auth_security;
pub mod avatars;
pub mod config;
pub mod health;
pub mod invitations;
pub mod projects;
pub mod providers;
pub mod server_update;
pub mod util;

use axum::Router;
use axum::http::{HeaderValue, Method, header};
use axum::routing::{delete, get, patch, post, put};
use tower_http::cors::{AllowOrigin, CorsLayer};
use tower_http::services::{ServeDir, ServeFile};
use tower_http::trace::TraceLayer;

use crate::state::AppState;

pub fn build_router(state: AppState) -> Router {
    let api = Router::new()
        .route("/health", get(health::health))
        .route("/settings/public", get(config::get_public_settings))
        .route(
            "/config/session",
            get(config::session)
                .post(config::login)
                .delete(config::logout),
        )
        .route(
            "/config",
            get(config::get_config).patch(config::update_config),
        )
        .route("/config/mail/test", post(config::test_mail))
        .route(
            "/config/update",
            get(config::get_update).post(config::trigger_update),
        )
        .route("/auth/register", post(auth::register))
        .route("/auth/guest", post(auth::guest_login))
        .route("/auth/login", post(auth::login))
        .route("/auth/login/2fa", post(auth_security::login_totp))
        .route("/auth/email/verify", post(auth_email::verify_email))
        .route("/auth/email/resend", post(auth_email::resend_verification))
        .route("/auth/password/forgot", post(auth_email::forgot_password))
        .route("/auth/password/reset", post(auth_email::reset_password))
        .route("/auth/login/options", post(auth_security::login_options))
        .route("/auth/logout", post(auth::logout))
        .route("/auth/me", get(auth::me).patch(auth::update_me))
        .route("/auth/password", post(auth::change_password))
        .route("/auth/sessions", get(auth::list_sessions))
        .route(
            "/auth/sessions/revoke-others",
            post(auth::revoke_other_sessions),
        )
        .route("/auth/sessions/{session_id}", delete(auth::revoke_session))
        .route("/auth/2fa/setup", post(auth_security::totp_setup))
        .route("/auth/2fa/enable", post(auth_security::totp_enable))
        .route("/auth/2fa/disable", post(auth_security::totp_disable))
        .route("/auth/passkeys", get(auth_security::list_passkeys))
        .route(
            "/auth/passkeys/register/start",
            post(auth_security::passkey_register_start),
        )
        .route(
            "/auth/passkeys/register/finish",
            post(auth_security::passkey_register_finish),
        )
        .route(
            "/auth/passkeys/login/start",
            post(auth_security::passkey_login_start),
        )
        .route(
            "/auth/passkeys/login/finish",
            post(auth_security::passkey_login_finish),
        )
        .route(
            "/auth/passkeys/{passkey_id}",
            delete(auth_security::delete_passkey),
        )
        .route(
            "/avatars/{kind}/{owner_id}",
            get(avatars::get_avatar).delete(avatars::delete_avatar),
        )
        .route(
            "/avatars/{kind}/{owner_id}/upload",
            post(avatars::upload_avatar),
        )
        .route(
            "/avatars/{kind}/{owner_id}/regenerate",
            post(avatars::regenerate_avatar),
        )
        .route("/invitations/{token}", get(invitations::preview_invitation))
        .route(
            "/invitations/{token}/accept",
            post(invitations::accept_invitation),
        )
        .route(
            "/invitations/{token}/register",
            post(invitations::register_with_invitation),
        )
        .route(
            "/projects",
            get(projects::list_projects).post(projects::create_project),
        )
        .route(
            "/projects/{project_id}",
            patch(projects::update_project).delete(projects::delete_project),
        )
        .route(
            "/projects/{project_id}/members",
            get(projects::list_members),
        )
        .route(
            "/projects/{project_id}/members/{user_id}",
            patch(projects::update_member_roles).delete(projects::remove_member),
        )
        .route(
            "/projects/{project_id}/members/{user_id}/permissions",
            patch(projects::update_member_permissions),
        )
        .route(
            "/projects/{project_id}/roles",
            get(projects::list_roles).post(projects::create_role),
        )
        .route(
            "/projects/{project_id}/roles/order",
            patch(projects::reorder_roles),
        )
        .route(
            "/projects/{project_id}/roles/{role_id}",
            patch(projects::update_role).delete(projects::delete_role),
        )
        .route(
            "/projects/{project_id}/dismiss",
            post(projects::dismiss_project).delete(projects::undismiss_project),
        )
        .route(
            "/projects/{project_id}/invitations",
            get(projects::list_invitations).post(projects::create_invitation),
        )
        .route(
            "/projects/{project_id}/invitations/{invitation_id}",
            delete(projects::revoke_invitation),
        )
        .route(
            "/projects/{project_id}/providers",
            get(providers::list_providers).post(providers::create_provider),
        )
        .route(
            "/projects/{project_id}/providers/{provider_id}",
            get(providers::get_provider)
                .patch(providers::update_provider)
                .delete(providers::delete_provider),
        )
        .route(
            "/projects/{project_id}/providers/{provider_id}/resources",
            get(providers::list_resources),
        )
        .route(
            "/projects/{project_id}/audit",
            get(audit::list_audit_events),
        )
        .route("/projects/{project_id}/agents", get(agents::list_agents))
        .route(
            "/projects/{project_id}/machines",
            post(agents::create_machine),
        )
        .route(
            "/projects/{project_id}/machines/{machine_id}",
            patch(agents::rename_machine),
        )
        .route(
            "/projects/{project_id}/machines/{machine_id}/metrics",
            get(agents::get_machine_metrics),
        )
        .route(
            "/projects/{project_id}/machines/{machine_id}/install",
            get(agents::get_machine_install),
        )
        .route(
            "/projects/{project_id}/machines/{machine_id}/api-key",
            post(agents::regenerate_machine_api_key),
        )
        .route(
            "/projects/{project_id}/agents/{agent_id}",
            patch(agents::rename_agent).delete(agents::delete_agent),
        )
        .route(
            "/projects/{project_id}/agents/{agent_id}/terminal",
            get(agents::connect_terminal),
        )
        .route(
            "/projects/{project_id}/agents/{agent_id}/vnc",
            get(agents::connect_vnc),
        )
        .route(
            "/projects/{project_id}/agents/{agent_id}/metrics",
            get(agents::get_agent_metrics),
        )
        .route(
            "/projects/{project_id}/agents/{agent_id}/actions",
            post(agents::agent_action),
        )
        .route(
            "/projects/{project_id}/agents/{agent_id}/update",
            post(agents::update_agent),
        )
        .route(
            "/projects/{project_id}/agents/{agent_id}/resources/{resource_id}/actions",
            post(agents::virtual_resource_action),
        )
        .route(
            "/projects/{project_id}/agents/{agent_id}/resources/{resource_id}/terminal",
            get(agents::connect_resource_terminal),
        )
        .route(
            "/projects/{project_id}/agents/{agent_id}/resources/{resource_id}/vnc",
            get(agents::connect_resource_vnc),
        )
        .route(
            "/projects/{project_id}/agents/{agent_id}/resources/{resource_id}",
            delete(agents::remove_docker_container),
        )
        .route(
            "/projects/{project_id}/agents/{agent_id}/resources/{resource_id}/logs",
            get(agents::docker_container_logs),
        )
        .route(
            "/projects/{project_id}/agents/{agent_id}/docker/images",
            get(agents::list_docker_images),
        )
        .route(
            "/projects/{project_id}/agents/{agent_id}/docker/containers",
            post(agents::create_docker_container),
        )
        .route(
            "/projects/{project_id}/agents/{agent_id}/resources/{resource_id}/config",
            get(agents::inspect_docker_container).put(agents::update_docker_container),
        )
        .route(
            "/projects/{project_id}/agents/{agent_id}/files",
            get(agents::file_list),
        )
        .route(
            "/projects/{project_id}/agents/{agent_id}/files/read",
            get(agents::file_read),
        )
        .route(
            "/projects/{project_id}/agents/{agent_id}/files/write",
            put(agents::file_write),
        )
        .route(
            "/projects/{project_id}/agents/{agent_id}/files/create",
            post(agents::file_create),
        )
        .route(
            "/projects/{project_id}/agents/{agent_id}/files/delete",
            post(agents::file_delete),
        )
        .route(
            "/projects/{project_id}/agents/{agent_id}/files/transfer",
            post(agents::file_transfer),
        )
        .route("/agent/enroll", post(agents::enroll))
        .route("/agent/connect/{agent_id}", get(agents::connect_agent))
        .route("/agent/install.sh", get(agents::install_script))
        .route("/agent/uninstall.sh", get(agents::uninstall_script))
        .route("/agent/install.ps1", get(agents::install_script_windows))
        .route(
            "/agent/uninstall.ps1",
            get(agents::uninstall_script_windows),
        )
        .route("/agent/version/{target}", get(agents::agent_binary_version))
        .route("/agent/source.zip", get(agents::agent_source_archive))
        .with_state(state.clone());

    let mut router = Router::new().nest("/api", api);

    if let Some(web_dir) = &state.config.web_dir {
        let mut fallback = web_dir.join("200.html");
        if !fallback.is_file() {
            fallback = web_dir.join("index.html");
        }
        router = router.fallback_service(ServeDir::new(web_dir).fallback(ServeFile::new(fallback)));
    }

    router = router.layer(TraceLayer::new_for_http());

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
