use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(Agents::Table)
                    .add_column(ColumnDef::new(Agents::ProviderKind).string().null())
                    .add_column(ColumnDef::new(Agents::ProviderVersion).string().null())
                    .to_owned(),
            )
            .await?;

        manager
            .create_table(
                Table::create()
                    .table(AgentResources::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(AgentResources::Id)
                            .big_integer()
                            .not_null()
                            .primary_key(),
                    )
                    .col(
                        ColumnDef::new(AgentResources::AgentId)
                            .big_integer()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(AgentResources::ResourceId)
                            .string()
                            .not_null(),
                    )
                    .col(ColumnDef::new(AgentResources::Name).string().not_null())
                    .col(ColumnDef::new(AgentResources::Kind).string().not_null())
                    .col(ColumnDef::new(AgentResources::State).string().not_null())
                    .col(ColumnDef::new(AgentResources::Status).string().null())
                    .col(ColumnDef::new(AgentResources::CpuPercent).double().null())
                    .col(
                        ColumnDef::new(AgentResources::MemoryUsedBytes)
                            .big_integer()
                            .null(),
                    )
                    .col(
                        ColumnDef::new(AgentResources::MemoryTotalBytes)
                            .big_integer()
                            .null(),
                    )
                    .col(
                        ColumnDef::new(AgentResources::DiskUsedBytes)
                            .big_integer()
                            .null(),
                    )
                    .col(
                        ColumnDef::new(AgentResources::DiskTotalBytes)
                            .big_integer()
                            .null(),
                    )
                    .col(
                        ColumnDef::new(AgentResources::UptimeSeconds)
                            .big_integer()
                            .null(),
                    )
                    .col(ColumnDef::new(AgentResources::Node).string().null())
                    .col(ColumnDef::new(AgentResources::Image).string().null())
                    .col(ColumnDef::new(AgentResources::Vmid).big_integer().null())
                    .col(
                        ColumnDef::new(AgentResources::UpdatedAt)
                            .timestamp_with_time_zone()
                            .not_null(),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_agent_resources_agent")
                            .from(AgentResources::Table, AgentResources::AgentId)
                            .to(Agents::Table, Agents::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .name("ux_agent_resources_agent_resource")
                    .table(AgentResources::Table)
                    .col(AgentResources::AgentId)
                    .col(AgentResources::ResourceId)
                    .unique()
                    .to_owned(),
            )
            .await?;

        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(
                Table::drop()
                    .table(AgentResources::Table)
                    .if_exists()
                    .to_owned(),
            )
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(Agents::Table)
                    .drop_column(Agents::ProviderVersion)
                    .drop_column(Agents::ProviderKind)
                    .to_owned(),
            )
            .await?;
        Ok(())
    }
}

#[derive(DeriveIden)]
enum Agents {
    Table,
    Id,
    ProviderKind,
    ProviderVersion,
}

#[derive(DeriveIden)]
enum AgentResources {
    Table,
    Id,
    AgentId,
    ResourceId,
    Name,
    Kind,
    State,
    Status,
    CpuPercent,
    MemoryUsedBytes,
    MemoryTotalBytes,
    DiskUsedBytes,
    DiskTotalBytes,
    UptimeSeconds,
    Node,
    Image,
    Vmid,
    UpdatedAt,
}
