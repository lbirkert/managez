use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(AgentResources::Table)
                    .add_column(ColumnDef::new(AgentResources::DisplayName).string().null())
                    .to_owned(),
            )
            .await?;

        manager
            .create_table(
                Table::create()
                    .table(AgentResourceMetrics::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(AgentResourceMetrics::Id)
                            .big_integer()
                            .not_null()
                            .primary_key(),
                    )
                    .col(
                        ColumnDef::new(AgentResourceMetrics::ResourceId)
                            .big_integer()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(AgentResourceMetrics::RecordedAt)
                            .timestamp_with_time_zone()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(AgentResourceMetrics::CpuPercent)
                            .double()
                            .null(),
                    )
                    .col(
                        ColumnDef::new(AgentResourceMetrics::MemoryUsedBytes)
                            .big_integer()
                            .null(),
                    )
                    .col(
                        ColumnDef::new(AgentResourceMetrics::MemoryTotalBytes)
                            .big_integer()
                            .null(),
                    )
                    .col(
                        ColumnDef::new(AgentResourceMetrics::DiskUsedBytes)
                            .big_integer()
                            .null(),
                    )
                    .col(
                        ColumnDef::new(AgentResourceMetrics::DiskTotalBytes)
                            .big_integer()
                            .null(),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_agent_resource_metrics_resource")
                            .from(
                                AgentResourceMetrics::Table,
                                AgentResourceMetrics::ResourceId,
                            )
                            .to(AgentResources::Table, AgentResources::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .name("ix_agent_resource_metrics_resource_recorded")
                    .table(AgentResourceMetrics::Table)
                    .col(AgentResourceMetrics::ResourceId)
                    .col(AgentResourceMetrics::RecordedAt)
                    .to_owned(),
            )
            .await?;

        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(
                Table::drop()
                    .table(AgentResourceMetrics::Table)
                    .if_exists()
                    .to_owned(),
            )
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(AgentResources::Table)
                    .drop_column(AgentResources::DisplayName)
                    .to_owned(),
            )
            .await?;
        Ok(())
    }
}

#[derive(DeriveIden)]
enum AgentResources {
    Table,
    Id,
    DisplayName,
}

#[derive(DeriveIden)]
enum AgentResourceMetrics {
    Table,
    Id,
    ResourceId,
    RecordedAt,
    CpuPercent,
    MemoryUsedBytes,
    MemoryTotalBytes,
    DiskUsedBytes,
    DiskTotalBytes,
}
