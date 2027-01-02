use chrono::Utc;
use managez_core::Permission;
use managez_db::entities::server_config;
use sea_orm::sea_query::OnConflict;
use sea_orm::{ActiveValue::Set, ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter};
use serde::{Deserialize, Serialize};

use crate::error::{ApiError, ApiResult};

const GENERAL_KEY: &str = "general";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct MailSettings {
    pub enabled: bool,
    pub host: String,
    pub port: u16,
    pub security: String,
    pub username: String,
    pub password: String,
    pub from_email: String,
    pub from_name: String,
}

impl Default for MailSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            host: String::new(),
            port: 587,
            security: "starttls".to_owned(),
            username: String::new(),
            password: String::new(),
            from_email: String::new(),
            from_name: "managez".to_owned(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerSettings {
    pub allow_registration: bool,
    pub require_email_verification: bool,
    pub guest_access_enabled: bool,
    #[serde(default = "default_guest_permissions")]
    pub guest_permissions: Vec<Permission>,
    pub app_url: String,
    pub mail: MailSettings,
}

impl Default for ServerSettings {
    fn default() -> Self {
        Self {
            allow_registration: true,
            require_email_verification: false,
            guest_access_enabled: false,
            guest_permissions: default_guest_permissions(),
            app_url: String::new(),
            mail: MailSettings::default(),
        }
    }
}

/// Wire format for the config dashboard. Secrets are never returned.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PublicSettings {
    pub allow_registration: bool,
    pub require_email_verification: bool,
    pub guest_access_enabled: bool,
    pub guest_permissions: Vec<Permission>,
    pub app_url: String,
    pub mail: PublicMailSettings,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PublicMailSettings {
    pub enabled: bool,
    pub host: String,
    pub port: u16,
    pub security: String,
    pub username: String,
    pub password_set: bool,
    pub from_email: String,
    pub from_name: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct SettingsUpdate {
    pub allow_registration: bool,
    pub require_email_verification: bool,
    #[serde(default)]
    pub guest_access_enabled: bool,
    #[serde(default = "default_guest_permissions")]
    pub guest_permissions: Vec<Permission>,
    #[serde(default)]
    pub app_url: String,
    pub mail: MailSettingsUpdate,
}

#[derive(Clone, Debug, Deserialize)]
pub struct MailSettingsUpdate {
    pub enabled: bool,
    #[serde(default)]
    pub host: String,
    pub port: u16,
    #[serde(default = "default_security")]
    pub security: String,
    #[serde(default)]
    pub username: String,
    /// `None` preserves the stored password; `Some("")` clears it.
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub from_email: String,
    #[serde(default)]
    pub from_name: String,
}

fn default_security() -> String {
    "starttls".to_owned()
}

pub fn default_guest_permissions() -> Vec<Permission> {
    use Permission::*;
    [
        MembersRead,
        ProvidersRead,
        AgentsRead,
        AgentsDetailsRead,
        AgentsMetricsRead,
        ResourcesRead,
        ResourcesLogsRead,
        FilesRead,
    ]
    .into_iter()
    .collect()
}

impl ServerSettings {
    pub fn public(&self) -> PublicSettings {
        PublicSettings {
            allow_registration: self.allow_registration,
            require_email_verification: self.require_email_verification,
            guest_access_enabled: self.guest_access_enabled,
            guest_permissions: self.guest_permissions.clone(),
            app_url: self.app_url.clone(),
            mail: PublicMailSettings {
                enabled: self.mail.enabled,
                host: self.mail.host.clone(),
                port: self.mail.port,
                security: self.mail.security.clone(),
                username: self.mail.username.clone(),
                password_set: !self.mail.password.is_empty(),
                from_email: self.mail.from_email.clone(),
                from_name: self.mail.from_name.clone(),
            },
        }
    }

    pub fn apply_update(&mut self, update: SettingsUpdate) -> ApiResult<()> {
        if update.require_email_verification && !update.mail.enabled {
            return Err(ApiError::Validation(
                "email verification requires the mail server to be enabled".to_owned(),
            ));
        }
        if update.mail.enabled {
            if update.mail.host.trim().is_empty() {
                return Err(ApiError::Validation(
                    "SMTP host is required when mail is enabled".to_owned(),
                ));
            }
            if update.mail.from_email.trim().is_empty() || !update.mail.from_email.contains('@') {
                return Err(ApiError::Validation(
                    "a valid sender email address is required".to_owned(),
                ));
            }
            match update.mail.security.as_str() {
                "starttls" | "tls" | "none" => {}
                _ => {
                    return Err(ApiError::Validation(
                        "mail security must be starttls, tls, or none".to_owned(),
                    ));
                }
            }
        }
        let password = match update.mail.password {
            Some(value) => value,
            None => self.mail.password.clone(),
        };
        self.allow_registration = update.allow_registration;
        self.require_email_verification = update.require_email_verification;
        self.guest_access_enabled = update.guest_access_enabled;
        self.guest_permissions = update.guest_permissions;
        self.app_url = update.app_url.trim().trim_end_matches('/').to_owned();
        self.mail = MailSettings {
            enabled: update.mail.enabled,
            host: update.mail.host.trim().to_owned(),
            port: update.mail.port,
            security: update.mail.security,
            username: update.mail.username.trim().to_owned(),
            password,
            from_email: update.mail.from_email.trim().to_owned(),
            from_name: update.mail.from_name.trim().to_owned(),
        };
        Ok(())
    }
}

pub async fn load_settings(db: &impl ConnectionTrait) -> ApiResult<ServerSettings> {
    let row = server_config::Entity::find()
        .filter(server_config::Column::Key.eq(GENERAL_KEY))
        .one(db)
        .await?;
    match row {
        Some(row) => serde_json::from_value(row.value).map_err(|e| {
            ApiError::Internal(anyhow::anyhow!("invalid stored server settings: {e}"))
        }),
        None => Ok(ServerSettings::default()),
    }
}

pub async fn save_settings(db: &impl ConnectionTrait, settings: &ServerSettings) -> ApiResult<()> {
    let value = serde_json::to_value(settings)
        .map_err(|e| ApiError::Internal(anyhow::anyhow!("encode server settings: {e}")))?;
    let row = server_config::ActiveModel {
        key: Set(GENERAL_KEY.to_owned()),
        value: Set(value),
        updated_at: Set(Utc::now().into()),
    };
    server_config::Entity::insert(row)
        .on_conflict(
            OnConflict::column(server_config::Column::Key)
                .update_columns([
                    server_config::Column::Value,
                    server_config::Column::UpdatedAt,
                ])
                .to_owned(),
        )
        .exec(db)
        .await?;
    Ok(())
}
