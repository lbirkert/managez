use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // The original domain called these "organizations"; product language is
        // now "projects". Rename in place so existing data and foreign keys are
        // preserved.
        manager
            .rename_table(
                Table::rename()
                    .table(Organizations::Table, Projects::Table)
                    .to_owned(),
            )
            .await?;

        manager
            .alter_table(
                Table::alter()
                    .table(Memberships::Table)
                    .rename_column(Memberships::OrganizationId, Memberships::ProjectId)
                    .to_owned(),
            )
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(ProviderConnections::Table)
                    .rename_column(
                        ProviderConnections::OrganizationId,
                        ProviderConnections::ProjectId,
                    )
                    .to_owned(),
            )
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(AuditEvents::Table)
                    .rename_column(AuditEvents::OrganizationId, AuditEvents::ProjectId)
                    .to_owned(),
            )
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(AgentEnrollmentTokens::Table)
                    .rename_column(
                        AgentEnrollmentTokens::OrganizationId,
                        AgentEnrollmentTokens::ProjectId,
                    )
                    .to_owned(),
            )
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(Agents::Table)
                    .rename_column(Agents::OrganizationId, Agents::ProjectId)
                    .to_owned(),
            )
            .await?;

        manager
            .create_table(
                Table::create()
                    .table(ProjectInvitations::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(ProjectInvitations::Id)
                            .big_integer()
                            .not_null()
                            .primary_key(),
                    )
                    .col(
                        ColumnDef::new(ProjectInvitations::ProjectId)
                            .big_integer()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(ProjectInvitations::Email)
                            .string()
                            .not_null(),
                    )
                    .col(ColumnDef::new(ProjectInvitations::Role).string().not_null())
                    .col(
                        ColumnDef::new(ProjectInvitations::TokenHash)
                            .string()
                            .not_null()
                            .unique_key(),
                    )
                    .col(
                        ColumnDef::new(ProjectInvitations::InvitedBy)
                            .big_integer()
                            .null(),
                    )
                    .col(
                        ColumnDef::new(ProjectInvitations::ExpiresAt)
                            .timestamp_with_time_zone()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(ProjectInvitations::AcceptedAt)
                            .timestamp_with_time_zone()
                            .null(),
                    )
                    .col(
                        ColumnDef::new(ProjectInvitations::AcceptedBy)
                            .big_integer()
                            .null(),
                    )
                    .col(
                        ColumnDef::new(ProjectInvitations::CreatedAt)
                            .timestamp_with_time_zone()
                            .not_null(),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_project_invitations_project")
                            .from(ProjectInvitations::Table, ProjectInvitations::ProjectId)
                            .to(Projects::Table, Projects::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_project_invitations_invited_by")
                            .from(ProjectInvitations::Table, ProjectInvitations::InvitedBy)
                            .to(Users::Table, Users::Id)
                            .on_delete(ForeignKeyAction::SetNull),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_project_invitations_accepted_by")
                            .from(ProjectInvitations::Table, ProjectInvitations::AcceptedBy)
                            .to(Users::Table, Users::Id)
                            .on_delete(ForeignKeyAction::SetNull),
                    )
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .name("ix_project_invitations_project")
                    .table(ProjectInvitations::Table)
                    .col(ProjectInvitations::ProjectId)
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(
                Index::create()
                    .name("ix_project_invitations_email")
                    .table(ProjectInvitations::Table)
                    .col(ProjectInvitations::Email)
                    .to_owned(),
            )
            .await?;

        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(
                Table::drop()
                    .table(ProjectInvitations::Table)
                    .if_exists()
                    .to_owned(),
            )
            .await?;

        manager
            .alter_table(
                Table::alter()
                    .table(Agents::Table)
                    .rename_column(Agents::ProjectId, Agents::OrganizationId)
                    .to_owned(),
            )
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(AgentEnrollmentTokens::Table)
                    .rename_column(
                        AgentEnrollmentTokens::ProjectId,
                        AgentEnrollmentTokens::OrganizationId,
                    )
                    .to_owned(),
            )
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(AuditEvents::Table)
                    .rename_column(AuditEvents::ProjectId, AuditEvents::OrganizationId)
                    .to_owned(),
            )
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(ProviderConnections::Table)
                    .rename_column(
                        ProviderConnections::ProjectId,
                        ProviderConnections::OrganizationId,
                    )
                    .to_owned(),
            )
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(Memberships::Table)
                    .rename_column(Memberships::ProjectId, Memberships::OrganizationId)
                    .to_owned(),
            )
            .await?;
        manager
            .rename_table(
                Table::rename()
                    .table(Projects::Table, Organizations::Table)
                    .to_owned(),
            )
            .await?;
        Ok(())
    }
}

#[derive(DeriveIden)]
enum Organizations {
    Table,
}

#[derive(DeriveIden)]
enum Projects {
    Table,
    Id,
}

#[derive(DeriveIden)]
enum Memberships {
    Table,
    OrganizationId,
    ProjectId,
}

#[derive(DeriveIden)]
enum ProviderConnections {
    Table,
    OrganizationId,
    ProjectId,
}

#[derive(DeriveIden)]
enum AuditEvents {
    Table,
    OrganizationId,
    ProjectId,
}

#[derive(DeriveIden)]
enum AgentEnrollmentTokens {
    Table,
    OrganizationId,
    ProjectId,
}

#[derive(DeriveIden)]
enum Agents {
    Table,
    OrganizationId,
    ProjectId,
}

#[derive(DeriveIden)]
enum ProjectInvitations {
    Table,
    Id,
    ProjectId,
    Email,
    Role,
    TokenHash,
    InvitedBy,
    ExpiresAt,
    AcceptedAt,
    AcceptedBy,
    CreatedAt,
}

#[derive(DeriveIden)]
enum Users {
    Table,
    Id,
}
