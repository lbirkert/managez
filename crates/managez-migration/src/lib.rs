pub use sea_orm_migration::prelude::*;

mod m20261230_000001_initial;
mod m20261231_000001_agents;
mod m20261232_000001_projects_and_invitations;
mod m20261233_000001_agent_metrics;
mod m20261234_000001_enrollment_token_plaintext;
mod m20261235_000001_auth_two_factor_passkeys;
mod m20261236_000001_avatars;
mod m20261237_000001_virtualization;
mod m20261238_000001_host_details;
mod m20261239_000001_flat_machines;
mod m20261240_000001_machine_api_keys;
mod m20261241_000001_server_admin;
mod m20261242_000001_server_config_mail;
mod m20261243_000001_agent_updating;
mod m20261244_000001_permissions_guest_projects;
mod m20261245_000001_project_role_rules;
mod m20261246_000001_multi_virtualization;
mod m20261247_000001_resource_network;
mod m20261248_000001_discord_permissions_guests;

pub struct Migrator;

#[async_trait::async_trait]
impl MigratorTrait for Migrator {
    fn migrations() -> Vec<Box<dyn MigrationTrait>> {
        vec![
            Box::new(m20261230_000001_initial::Migration),
            Box::new(m20261231_000001_agents::Migration),
            Box::new(m20261232_000001_projects_and_invitations::Migration),
            Box::new(m20261233_000001_agent_metrics::Migration),
            Box::new(m20261234_000001_enrollment_token_plaintext::Migration),
            Box::new(m20261235_000001_auth_two_factor_passkeys::Migration),
            Box::new(m20261236_000001_avatars::Migration),
            Box::new(m20261237_000001_virtualization::Migration),
            Box::new(m20261238_000001_host_details::Migration),
            Box::new(m20261239_000001_flat_machines::Migration),
            Box::new(m20261240_000001_machine_api_keys::Migration),
            Box::new(m20261241_000001_server_admin::Migration),
            Box::new(m20261242_000001_server_config_mail::Migration),
            Box::new(m20261243_000001_agent_updating::Migration),
            Box::new(m20261244_000001_permissions_guest_projects::Migration),
            Box::new(m20261245_000001_project_role_rules::Migration),
            Box::new(m20261246_000001_multi_virtualization::Migration),
            Box::new(m20261247_000001_resource_network::Migration),
            Box::new(m20261248_000001_discord_permissions_guests::Migration),
        ]
    }
}
