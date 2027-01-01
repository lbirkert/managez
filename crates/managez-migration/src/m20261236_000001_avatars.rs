use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table(Avatars::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(Avatars::Id)
                            .big_integer()
                            .not_null()
                            .primary_key(),
                    )
                    .col(ColumnDef::new(Avatars::Kind).string().not_null())
                    .col(ColumnDef::new(Avatars::OwnerId).big_integer().not_null())
                    .col(ColumnDef::new(Avatars::Seed).string().not_null())
                    .col(ColumnDef::new(Avatars::Data).binary().null())
                    .col(ColumnDef::new(Avatars::Mime).string().null())
                    .col(
                        ColumnDef::new(Avatars::UpdatedAt)
                            .timestamp_with_time_zone()
                            .not_null(),
                    )
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .name("ux_avatars_kind_owner")
                    .table(Avatars::Table)
                    .col(Avatars::Kind)
                    .col(Avatars::OwnerId)
                    .unique()
                    .to_owned(),
            )
            .await?;

        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(Avatars::Table).to_owned())
            .await?;
        Ok(())
    }
}

#[derive(DeriveIden)]
enum Avatars {
    Table,
    Id,
    Kind,
    OwnerId,
    Seed,
    Data,
    Mime,
    UpdatedAt,
}
