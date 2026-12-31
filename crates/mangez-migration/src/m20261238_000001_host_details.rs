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
                    .add_column(
                        ColumnDef::new(Agents::HostInfo)
                            .json_binary()
                            .not_null()
                            .default(Expr::value("{}")),
                    )
                    .add_column(
                        ColumnDef::new(Agents::ProviderInfo)
                            .json_binary()
                            .not_null()
                            .default(Expr::value("[]")),
                    )
                    .to_owned(),
            )
            .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(Agents::Table)
                    .drop_column(Agents::ProviderInfo)
                    .drop_column(Agents::HostInfo)
                    .to_owned(),
            )
            .await?;
        Ok(())
    }
}

#[derive(DeriveIden)]
enum Agents {
    Table,
    HostInfo,
    ProviderInfo,
}
