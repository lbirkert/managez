use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table(ProjectRoles::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(ProjectRoles::Id)
                            .big_integer()
                            .not_null()
                            .primary_key(),
                    )
                    .col(
                        ColumnDef::new(ProjectRoles::ProjectId)
                            .big_integer()
                            .not_null(),
                    )
                    .col(ColumnDef::new(ProjectRoles::Name).string().not_null())
                    .col(ColumnDef::new(ProjectRoles::Position).integer().not_null())
                    .col(
                        ColumnDef::new(ProjectRoles::Permissions)
                            .json_binary()
                            .null(),
                    )
                    .col(
                        ColumnDef::new(ProjectRoles::CreatedAt)
                            .timestamp_with_time_zone()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(ProjectRoles::UpdatedAt)
                            .timestamp_with_time_zone()
                            .not_null(),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_project_roles_project")
                            .from(ProjectRoles::Table, ProjectRoles::ProjectId)
                            .to(Projects::Table, Projects::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .name("ux_project_roles_project_name")
                    .table(ProjectRoles::Table)
                    .col(ProjectRoles::ProjectId)
                    .col(ProjectRoles::Name)
                    .unique()
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .name("ix_project_roles_project_position")
                    .table(ProjectRoles::Table)
                    .col(ProjectRoles::ProjectId)
                    .col(ProjectRoles::Position)
                    .to_owned(),
            )
            .await?;

        manager
            .alter_table(
                Table::alter()
                    .table(Memberships::Table)
                    .add_column(ColumnDef::new(Memberships::Roles).json_binary().null())
                    .to_owned(),
            )
            .await?;

        manager
            .alter_table(
                Table::alter()
                    .table(ProjectInvitations::Table)
                    .add_column(
                        ColumnDef::new(ProjectInvitations::Kind)
                            .string()
                            .not_null()
                            .default("email"),
                    )
                    .add_column(
                        ColumnDef::new(ProjectInvitations::Roles)
                            .json_binary()
                            .null(),
                    )
                    .add_column(
                        ColumnDef::new(ProjectInvitations::MaxUsages)
                            .integer()
                            .null(),
                    )
                    .add_column(
                        ColumnDef::new(ProjectInvitations::Uses)
                            .integer()
                            .not_null()
                            .default(0),
                    )
                    .add_column(
                        ColumnDef::new(ProjectInvitations::GuestJoinsAllowed)
                            .boolean()
                            .not_null()
                            .default(false),
                    )
                    .add_column(ColumnDef::new(ProjectInvitations::Token).text().null())
                    .to_owned(),
            )
            .await?;

        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(ProjectInvitations::Table)
                    .drop_column(ProjectInvitations::Token)
                    .drop_column(ProjectInvitations::GuestJoinsAllowed)
                    .drop_column(ProjectInvitations::Uses)
                    .drop_column(ProjectInvitations::MaxUsages)
                    .drop_column(ProjectInvitations::Roles)
                    .drop_column(ProjectInvitations::Kind)
                    .to_owned(),
            )
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(Memberships::Table)
                    .drop_column(Memberships::Roles)
                    .to_owned(),
            )
            .await?;
        manager
            .drop_table(Table::drop().table(ProjectRoles::Table).to_owned())
            .await?;
        Ok(())
    }
}

#[derive(DeriveIden)]
enum ProjectRoles {
    Table,
    Id,
    ProjectId,
    Name,
    Position,
    Permissions,
    CreatedAt,
    UpdatedAt,
}

#[derive(DeriveIden)]
enum Projects {
    Table,
    Id,
}

#[derive(DeriveIden)]
enum Memberships {
    Table,
    Roles,
}

#[derive(DeriveIden)]
enum ProjectInvitations {
    Table,
    Kind,
    Roles,
    MaxUsages,
    Uses,
    GuestJoinsAllowed,
    Token,
}
