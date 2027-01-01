use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table(AgentEnrollmentTokens::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(AgentEnrollmentTokens::Id)
                            .big_integer()
                            .not_null()
                            .primary_key(),
                    )
                    .col(
                        ColumnDef::new(AgentEnrollmentTokens::OrganizationId)
                            .big_integer()
                            .not_null(),
                    )
                    .col(ColumnDef::new(AgentEnrollmentTokens::Name).string().null())
                    .col(
                        ColumnDef::new(AgentEnrollmentTokens::TokenHash)
                            .string()
                            .not_null()
                            .unique_key(),
                    )
                    .col(
                        ColumnDef::new(AgentEnrollmentTokens::CreatedBy)
                            .big_integer()
                            .null(),
                    )
                    .col(
                        ColumnDef::new(AgentEnrollmentTokens::ExpiresAt)
                            .timestamp_with_time_zone()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(AgentEnrollmentTokens::UsedAt)
                            .timestamp_with_time_zone()
                            .null(),
                    )
                    .col(
                        ColumnDef::new(AgentEnrollmentTokens::CreatedAt)
                            .timestamp_with_time_zone()
                            .not_null(),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_agent_enrollment_tokens_organization")
                            .from(
                                AgentEnrollmentTokens::Table,
                                AgentEnrollmentTokens::OrganizationId,
                            )
                            .to(Organizations::Table, Organizations::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_agent_enrollment_tokens_created_by")
                            .from(
                                AgentEnrollmentTokens::Table,
                                AgentEnrollmentTokens::CreatedBy,
                            )
                            .to(Users::Table, Users::Id)
                            .on_delete(ForeignKeyAction::SetNull),
                    )
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .name("ix_agent_enrollment_tokens_org")
                    .table(AgentEnrollmentTokens::Table)
                    .col(AgentEnrollmentTokens::OrganizationId)
                    .to_owned(),
            )
            .await?;

        manager
            .create_table(
                Table::create()
                    .table(Agents::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(Agents::Id)
                            .big_integer()
                            .not_null()
                            .primary_key(),
                    )
                    .col(
                        ColumnDef::new(Agents::OrganizationId)
                            .big_integer()
                            .not_null(),
                    )
                    .col(ColumnDef::new(Agents::Name).string().not_null())
                    .col(ColumnDef::new(Agents::Hostname).string().not_null())
                    .col(ColumnDef::new(Agents::Os).string().not_null())
                    .col(ColumnDef::new(Agents::Arch).string().not_null())
                    .col(ColumnDef::new(Agents::AgentVersion).string().null())
                    .col(
                        ColumnDef::new(Agents::TokenHash)
                            .string()
                            .not_null()
                            .unique_key(),
                    )
                    .col(
                        ColumnDef::new(Agents::Status)
                            .string()
                            .not_null()
                            .default("offline"),
                    )
                    .col(
                        ColumnDef::new(Agents::LastSeenAt)
                            .timestamp_with_time_zone()
                            .null(),
                    )
                    .col(ColumnDef::new(Agents::UptimeSeconds).big_integer().null())
                    .col(ColumnDef::new(Agents::CpuPercent).double().null())
                    .col(ColumnDef::new(Agents::MemoryUsedBytes).big_integer().null())
                    .col(
                        ColumnDef::new(Agents::MemoryTotalBytes)
                            .big_integer()
                            .null(),
                    )
                    .col(ColumnDef::new(Agents::DiskUsedBytes).big_integer().null())
                    .col(ColumnDef::new(Agents::DiskTotalBytes).big_integer().null())
                    .col(
                        ColumnDef::new(Agents::Metadata)
                            .json_binary()
                            .not_null()
                            .default(Expr::value("{}")),
                    )
                    .col(
                        ColumnDef::new(Agents::CreatedAt)
                            .timestamp_with_time_zone()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(Agents::UpdatedAt)
                            .timestamp_with_time_zone()
                            .not_null(),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_agents_organization")
                            .from(Agents::Table, Agents::OrganizationId)
                            .to(Organizations::Table, Organizations::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .name("ux_agents_org_name")
                    .table(Agents::Table)
                    .col(Agents::OrganizationId)
                    .col(Agents::Name)
                    .unique()
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .name("ix_agents_org")
                    .table(Agents::Table)
                    .col(Agents::OrganizationId)
                    .to_owned(),
            )
            .await?;

        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(Agents::Table).if_exists().to_owned())
            .await?;
        manager
            .drop_table(
                Table::drop()
                    .table(AgentEnrollmentTokens::Table)
                    .if_exists()
                    .to_owned(),
            )
            .await?;
        Ok(())
    }
}

#[derive(DeriveIden)]
enum AgentEnrollmentTokens {
    Table,
    Id,
    OrganizationId,
    Name,
    TokenHash,
    CreatedBy,
    ExpiresAt,
    UsedAt,
    CreatedAt,
}

#[derive(DeriveIden)]
enum Agents {
    Table,
    Id,
    OrganizationId,
    Name,
    Hostname,
    Os,
    Arch,
    AgentVersion,
    TokenHash,
    Status,
    LastSeenAt,
    UptimeSeconds,
    CpuPercent,
    MemoryUsedBytes,
    MemoryTotalBytes,
    DiskUsedBytes,
    DiskTotalBytes,
    Metadata,
    CreatedAt,
    UpdatedAt,
}

#[derive(DeriveIden)]
enum Organizations {
    Table,
    Id,
}

#[derive(DeriveIden)]
enum Users {
    Table,
    Id,
}
