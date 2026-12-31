use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(Users::Table)
                    .add_column(ColumnDef::new(Users::TotpSecret).text().null())
                    .add_column(ColumnDef::new(Users::TotpPendingSecret).text().null())
                    .add_column(
                        ColumnDef::new(Users::TotpEnabled)
                            .boolean()
                            .not_null()
                            .default(false),
                    )
                    .add_column(ColumnDef::new(Users::TotpLastStep).big_integer().null())
                    .add_column(
                        ColumnDef::new(Users::TotpRecoveryCodes)
                            .json_binary()
                            .not_null()
                            .default(Expr::value("[]")),
                    )
                    .to_owned(),
            )
            .await?;

        manager
            .create_table(
                Table::create()
                    .table(AuthChallenges::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(AuthChallenges::Id)
                            .big_integer()
                            .not_null()
                            .primary_key(),
                    )
                    .col(
                        ColumnDef::new(AuthChallenges::UserId)
                            .big_integer()
                            .not_null(),
                    )
                    .col(ColumnDef::new(AuthChallenges::Kind).string().not_null())
                    .col(
                        ColumnDef::new(AuthChallenges::TokenHash)
                            .string()
                            .not_null()
                            .unique_key(),
                    )
                    .col(ColumnDef::new(AuthChallenges::State).json_binary().null())
                    .col(
                        ColumnDef::new(AuthChallenges::ExpiresAt)
                            .timestamp_with_time_zone()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(AuthChallenges::Attempts)
                            .integer()
                            .not_null()
                            .default(0),
                    )
                    .col(
                        ColumnDef::new(AuthChallenges::CreatedAt)
                            .timestamp_with_time_zone()
                            .not_null(),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_auth_challenges_user")
                            .from(AuthChallenges::Table, AuthChallenges::UserId)
                            .to(Users::Table, Users::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .name("ix_auth_challenges_user_kind")
                    .table(AuthChallenges::Table)
                    .col(AuthChallenges::UserId)
                    .col(AuthChallenges::Kind)
                    .to_owned(),
            )
            .await?;

        manager
            .create_table(
                Table::create()
                    .table(UserPasskeys::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(UserPasskeys::Id)
                            .big_integer()
                            .not_null()
                            .primary_key(),
                    )
                    .col(
                        ColumnDef::new(UserPasskeys::UserId)
                            .big_integer()
                            .not_null(),
                    )
                    .col(ColumnDef::new(UserPasskeys::Name).string().not_null())
                    .col(
                        ColumnDef::new(UserPasskeys::CredentialId)
                            .text()
                            .not_null()
                            .unique_key(),
                    )
                    .col(
                        ColumnDef::new(UserPasskeys::Passkey)
                            .json_binary()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(UserPasskeys::CreatedAt)
                            .timestamp_with_time_zone()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(UserPasskeys::LastUsedAt)
                            .timestamp_with_time_zone()
                            .null(),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_user_passkeys_user")
                            .from(UserPasskeys::Table, UserPasskeys::UserId)
                            .to(Users::Table, Users::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .name("ix_user_passkeys_user")
                    .table(UserPasskeys::Table)
                    .col(UserPasskeys::UserId)
                    .to_owned(),
            )
            .await?;

        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(UserPasskeys::Table).to_owned())
            .await?;
        manager
            .drop_table(Table::drop().table(AuthChallenges::Table).to_owned())
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(Users::Table)
                    .drop_column(Users::TotpRecoveryCodes)
                    .drop_column(Users::TotpLastStep)
                    .drop_column(Users::TotpEnabled)
                    .drop_column(Users::TotpPendingSecret)
                    .drop_column(Users::TotpSecret)
                    .to_owned(),
            )
            .await?;
        Ok(())
    }
}

#[derive(DeriveIden)]
enum Users {
    Table,
    Id,
    TotpSecret,
    TotpPendingSecret,
    TotpEnabled,
    TotpLastStep,
    TotpRecoveryCodes,
}

#[derive(DeriveIden)]
enum AuthChallenges {
    Table,
    Id,
    UserId,
    Kind,
    TokenHash,
    State,
    ExpiresAt,
    Attempts,
    CreatedAt,
}

#[derive(DeriveIden)]
enum UserPasskeys {
    Table,
    Id,
    UserId,
    Name,
    CredentialId,
    Passkey,
    CreatedAt,
    LastUsedAt,
}
