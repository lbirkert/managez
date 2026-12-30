pub use sea_orm_migration::prelude::*;

mod m20261230_000001_initial;
mod m20261231_000001_agents;
mod m20261232_000001_projects_and_invitations;

pub struct Migrator;

#[async_trait::async_trait]
impl MigratorTrait for Migrator {
    fn migrations() -> Vec<Box<dyn MigrationTrait>> {
        vec![
            Box::new(m20261230_000001_initial::Migration),
            Box::new(m20261231_000001_agents::Migration),
            Box::new(m20261232_000001_projects_and_invitations::Migration),
        ]
    }
}
