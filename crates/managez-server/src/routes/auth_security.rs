use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use chrono::{Duration, Utc};
use managez_auth::{
    generate_opaque_token, generate_recovery_code, hash_opaque_token, normalize_recovery_code,
    verify_password,
};
use managez_core::next_id;
use managez_db::{auth_challenge, user, user_passkey};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, QueryOrder, Set,
    TransactionTrait,
};
use serde::Deserialize;
use serde_json::{Value, json};
use totp_rs::{Algorithm, Builder, Secret, Totp};
use webauthn_rs::prelude::{
    Passkey, PasskeyAuthentication, PasskeyRegistration, PublicKeyCredential,
    RegisterPublicKeyCredential, Uuid,
};

use crate::auth::AuthSession;
use crate::authz::audit;
use crate::error::{ApiError, ApiResult};
use crate::routes::auth::{UserResponse, reject_guest, with_session_cookie};
use crate::routes::util::client_meta;
use crate::session::{build_session_cookie, create_session};
use crate::state::AppState;

pub const CHALLENGE_TOTP_LOGIN: &str = "totp_login";
pub const CHALLENGE_PASSKEY_REGISTER: &str = "passkey_register";
pub const CHALLENGE_PASSKEY_LOGIN: &str = "passkey_login";

const CHALLENGE_TTL_SECS: i64 = 300;
const CHALLENGE_MAX_ATTEMPTS: i32 = 5;
const RECOVERY_CODE_COUNT: usize = 8;
const TOTP_ISSUER: &str = "managez";

fn now() -> chrono::DateTime<chrono::FixedOffset> {
    Utc::now().fixed_offset()
}

pub(crate) async fn create_challenge(
    db: &DatabaseConnection,
    user_id: i64,
    kind: &str,
    state: Option<Value>,
) -> ApiResult<String> {
    let token = generate_opaque_token();
    let now = now();
    auth_challenge::ActiveModel {
        id: Set(next_id()),
        user_id: Set(user_id),
        kind: Set(kind.to_owned()),
        token_hash: Set(hash_opaque_token(&token)),
        state: Set(state),
        expires_at: Set(now + Duration::seconds(CHALLENGE_TTL_SECS)),
        attempts: Set(0),
        created_at: Set(now),
    }
    .insert(db)
    .await?;
    Ok(token)
}

async fn load_challenge(
    db: &DatabaseConnection,
    token: &str,
    kind: &str,
) -> ApiResult<auth_challenge::Model> {
    let hash = hash_opaque_token(token.trim());
    let challenge = auth_challenge::Entity::find()
        .filter(auth_challenge::Column::TokenHash.eq(hash))
        .one(db)
        .await?
        .ok_or(ApiError::Unauthorized)?;
    if challenge.kind != kind
        || challenge.expires_at <= now()
        || challenge.attempts >= CHALLENGE_MAX_ATTEMPTS
    {
        return Err(ApiError::Unauthorized);
    }
    Ok(challenge)
}

async fn fail_challenge(
    db: &DatabaseConnection,
    challenge: auth_challenge::Model,
) -> ApiResult<()> {
    let attempts = challenge.attempts + 1;
    let challenge_id = challenge.id;
    if attempts >= CHALLENGE_MAX_ATTEMPTS {
        auth_challenge::Entity::delete_many()
            .filter(auth_challenge::Column::Id.eq(challenge_id))
            .exec(db)
            .await?;
    } else {
        let mut active: auth_challenge::ActiveModel = challenge.into();
        active.attempts = Set(attempts);
        active.update(db).await?;
    }
    Ok(())
}

async fn delete_challenge(db: &DatabaseConnection, challenge_id: i64) -> ApiResult<()> {
    auth_challenge::Entity::delete_many()
        .filter(auth_challenge::Column::Id.eq(challenge_id))
        .exec(db)
        .await?;
    Ok(())
}

fn totp_for(secret_base32: &str, email: &str) -> ApiResult<Totp> {
    let secret = Secret::try_from_base32(secret_base32)
        .map_err(|e| ApiError::Internal(anyhow::anyhow!("stored TOTP secret is invalid: {e}")))?;
    Builder::new()
        .with_algorithm(Algorithm::SHA1)
        .with_secret(secret)
        .with_account_name(email)
        .with_issuer(Some(TOTP_ISSUER))
        .with_skew(1)
        .with_step_duration(30)
        .with_digits(6)
        .build()
        .map_err(|e| ApiError::Internal(anyhow::anyhow!("failed to configure TOTP: {e}")))
}

fn normalize_totp_code(raw: &str) -> String {
    raw.chars().filter(|c| !c.is_whitespace()).collect()
}

fn recovery_code_hashes(user: &user::Model) -> Vec<String> {
    serde_json::from_value::<Vec<String>>(user.totp_recovery_codes.clone()).unwrap_or_default()
}

async fn verify_password_for_user(user: &user::Model, password: Option<&str>) -> ApiResult<()> {
    match user.password_hash.as_deref() {
        Some(stored) => {
            let password = password.unwrap_or_default();
            if verify_password(password, stored).is_err() {
                return Err(ApiError::Validation(
                    "current password is incorrect".to_owned(),
                ));
            }
        }
        None => {
            if password.is_some_and(|v| !v.is_empty()) {
                return Err(ApiError::Validation(
                    "current password is incorrect".to_owned(),
                ));
            }
        }
    }
    Ok(())
}

/// Consume a one-time recovery code from a user row, updating the database.
async fn consume_recovery_code(
    db: &DatabaseConnection,
    user: &user::Model,
    raw_code: &str,
) -> ApiResult<Option<String>> {
    let normalized = normalize_recovery_code(raw_code);
    if normalized.is_empty() {
        return Ok(None);
    }
    let candidate_hash = hash_opaque_token(&normalized);
    let hashes = recovery_code_hashes(user);
    let Some(index) = hashes.iter().position(|hash| *hash == candidate_hash) else {
        return Ok(None);
    };

    let mut remaining = hashes;
    remaining.remove(index);
    let mut active: user::ActiveModel = user.clone().into();
    active.totp_recovery_codes = Set(json!(remaining));
    active.updated_at = Set(now());
    active.update(db).await?;
    Ok(Some(normalized))
}

/// Start two-factor authentication enrollment by generating a pending TOTP secret.
pub async fn totp_setup(
    State(state): State<AppState>,
    auth_session: AuthSession,
) -> ApiResult<Json<Value>> {
    reject_guest(&auth_session)?;
    if auth_session.user.totp_enabled {
        return Err(ApiError::Conflict(
            "two-factor authentication is already enabled".to_owned(),
        ));
    }

    let secret = Secret::generate();
    let secret_base32 = secret.to_base32();
    let totp = totp_for(&secret_base32, &auth_session.user.email)?;
    let otpauth_url = totp
        .to_url()
        .map_err(|e| ApiError::Internal(anyhow::anyhow!("failed to build otpauth URL: {e}")))?;
    let qr_base64 = totp
        .to_qr_base64()
        .map_err(|e| ApiError::Internal(anyhow::anyhow!("failed to build TOTP QR code: {e}")))?;

    let mut active: user::ActiveModel = auth_session.user.clone().into();
    active.totp_pending_secret = Set(Some(secret_base32.clone()));
    active.updated_at = Set(now());
    active.update(&state.db).await?;

    Ok(Json(json!({
        "secret": secret_base32,
        "otpauth_url": otpauth_url,
        "qr_png": format!("data:image/png;base64,{qr_base64}"),
    })))
}

#[derive(Debug, Deserialize)]
pub struct TotpEnableRequest {
    pub code: String,
}

/// Confirm the pending TOTP secret and issue one-time recovery codes.
pub async fn totp_enable(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Json(payload): Json<TotpEnableRequest>,
) -> ApiResult<Json<Value>> {
    reject_guest(&auth_session)?;
    if auth_session.user.totp_enabled {
        return Err(ApiError::Conflict(
            "two-factor authentication is already enabled".to_owned(),
        ));
    }
    let secret = auth_session
        .user
        .totp_pending_secret
        .clone()
        .ok_or_else(|| {
            ApiError::Validation("start two-factor setup before enabling it".to_owned())
        })?;
    let totp = totp_for(&secret, &auth_session.user.email)?;
    let code = normalize_totp_code(&payload.code);
    let Some(step) = totp.check_current(&code) else {
        return Err(ApiError::Validation(
            "invalid authentication code".to_owned(),
        ));
    };

    let recovery_codes: Vec<String> = (0..RECOVERY_CODE_COUNT)
        .map(|_| generate_recovery_code())
        .collect();
    let recovery_hashes: Vec<String> = recovery_codes
        .iter()
        .map(|code| hash_opaque_token(&normalize_recovery_code(code)))
        .collect();

    let mut active: user::ActiveModel = auth_session.user.clone().into();
    active.totp_secret = Set(Some(secret));
    active.totp_pending_secret = Set(None);
    active.totp_enabled = Set(true);
    active.totp_last_step = Set(Some(step.min(i64::MAX as u64) as i64));
    active.totp_recovery_codes = Set(json!(recovery_hashes));
    active.updated_at = Set(now());
    active.update(&state.db).await?;

    audit(
        &state.db,
        None,
        Some(auth_session.user.id),
        "auth.2fa_enabled",
        Some(auth_session.user.id.to_string()),
        json!({}),
    )
    .await;

    Ok(Json(json!({
        "ok": true,
        "recovery_codes": recovery_codes,
    })))
}

#[derive(Debug, Deserialize)]
pub struct TotpDisableRequest {
    pub password: Option<String>,
    pub code: String,
}

/// Disable TOTP after re-verifying the account password and a second factor.
pub async fn totp_disable(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Json(payload): Json<TotpDisableRequest>,
) -> ApiResult<Json<Value>> {
    reject_guest(&auth_session)?;
    if !auth_session.user.totp_enabled {
        return Err(ApiError::Conflict(
            "two-factor authentication is not enabled".to_owned(),
        ));
    }
    verify_password_for_user(&auth_session.user, payload.password.as_deref()).await?;

    let code = normalize_totp_code(&payload.code);
    let validated_totp = if !code.is_empty() && code.chars().all(|c| c.is_ascii_digit()) {
        let secret = auth_session
            .user
            .totp_secret
            .clone()
            .ok_or_else(|| ApiError::Internal(anyhow::anyhow!("TOTP secret missing")))?;
        let totp = totp_for(&secret, &auth_session.user.email)?;
        totp.check_current(&code).is_some()
    } else {
        false
    };
    let consumed_recovery = if validated_totp {
        None
    } else {
        consume_recovery_code(&state.db, &auth_session.user, &payload.code).await?
    };
    if !validated_totp && consumed_recovery.is_none() {
        return Err(ApiError::Validation(
            "invalid authentication code".to_owned(),
        ));
    }

    let mut active: user::ActiveModel = auth_session.user.clone().into();
    active.totp_secret = Set(None);
    active.totp_pending_secret = Set(None);
    active.totp_enabled = Set(false);
    active.totp_last_step = Set(None);
    active.totp_recovery_codes = Set(json!([]));
    active.updated_at = Set(now());
    active.update(&state.db).await?;

    audit(
        &state.db,
        None,
        Some(auth_session.user.id),
        "auth.2fa_disabled",
        Some(auth_session.user.id.to_string()),
        json!({}),
    )
    .await;

    Ok(Json(json!({ "ok": true })))
}

#[derive(Debug, Deserialize)]
pub struct TwoFactorLoginRequest {
    pub challenge_token: String,
    pub code: String,
}

/// Complete a password login that requires a TOTP or recovery code.
pub async fn login_totp(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<TwoFactorLoginRequest>,
) -> ApiResult<Response> {
    let challenge =
        load_challenge(&state.db, &payload.challenge_token, CHALLENGE_TOTP_LOGIN).await?;
    let user = user::Entity::find_by_id(challenge.user_id)
        .one(&state.db)
        .await?
        .ok_or(ApiError::Unauthorized)?;
    if !user.is_active || !user.totp_enabled {
        return Err(ApiError::Unauthorized);
    }
    crate::routes::auth_email::ensure_email_verified(&state, &user).await?;

    let code = normalize_totp_code(&payload.code);
    let is_totp_shape = code.len() == 6 && code.chars().all(|c| c.is_ascii_digit());
    let mut method = "totp";
    let mut matched_step: Option<i64> = None;

    if is_totp_shape {
        let secret = user.totp_secret.clone().ok_or(ApiError::Unauthorized)?;
        let totp = totp_for(&secret, &user.email)?;
        if let Some(step) = totp.check_current(&code) {
            let step = step.min(i64::MAX as u64) as i64;
            if user.totp_last_step.is_some_and(|last| step <= last) {
                fail_challenge(&state.db, challenge).await?;
                return Err(ApiError::Validation(
                    "authentication code was already used; wait for the next code".to_owned(),
                ));
            }
            matched_step = Some(step);
        }
    }

    let mut updated_user = user.clone();
    if matched_step.is_none() {
        method = "recovery_code";
        match consume_recovery_code(&state.db, &user, &payload.code).await? {
            Some(_) => {
                // Reload so the response reflects the remaining recovery codes if needed.
                if let Some(reloaded) = user::Entity::find_by_id(user.id).one(&state.db).await? {
                    updated_user = reloaded;
                }
            }
            None => {
                fail_challenge(&state.db, challenge).await?;
                return Err(ApiError::Validation(
                    "invalid authentication code".to_owned(),
                ));
            }
        }
    }

    if let Some(step) = matched_step {
        let mut active: user::ActiveModel = user.clone().into();
        active.totp_last_step = Set(Some(step));
        active.updated_at = Set(now());
        updated_user = active.update(&state.db).await?;
    }

    delete_challenge(&state.db, challenge.id).await?;

    let (ip, user_agent) = client_meta(&headers);
    let token = create_session(
        &state.db,
        updated_user.id,
        state.config.session_ttl_days,
        ip,
        user_agent,
    )
    .await?;

    audit(
        &state.db,
        None,
        Some(updated_user.id),
        "auth.login",
        Some(updated_user.id.to_string()),
        json!({ "method": "password+2fa", "second_factor": method }),
    )
    .await;

    let cookie = build_session_cookie(
        &token,
        state.config.session_ttl_days * 86_400,
        state.config.cookie_secure,
    );
    let user_response = UserResponse::load(&state.db, &updated_user).await?;
    Ok(with_session_cookie(
        StatusCode::OK,
        &json!({ "user": user_response }),
        cookie,
    ))
}

fn webauthn_user_id(user_id: i64) -> Uuid {
    Uuid::from_u128(user_id as u128)
}

fn credential_id_key(cred_id: &webauthn_rs::prelude::CredentialID) -> String {
    match serde_json::to_value(cred_id) {
        Ok(Value::String(value)) => value,
        Ok(other) => other.to_string(),
        Err(_) => format!("{cred_id:?}"),
    }
}

fn parse_passkey(model: &user_passkey::Model) -> ApiResult<Passkey> {
    serde_json::from_value::<Passkey>(model.passkey.clone())
        .map_err(|e| ApiError::Internal(anyhow::anyhow!("stored passkey is invalid: {e}")))
}

fn webauthn_error(err: impl std::fmt::Display) -> ApiError {
    ApiError::Validation(format!("passkey verification failed: {err}"))
}

#[derive(Debug, Deserialize)]
pub struct PasskeyRegisterFinishRequest {
    pub challenge_token: String,
    pub credential: Value,
    pub name: Option<String>,
}

/// Begin passkey registration for the signed-in user.
pub async fn passkey_register_start(
    State(state): State<AppState>,
    auth_session: AuthSession,
) -> ApiResult<Json<Value>> {
    reject_guest(&auth_session)?;
    let existing = user_passkey::Entity::find()
        .filter(user_passkey::Column::UserId.eq(auth_session.user.id))
        .all(&state.db)
        .await?;
    let exclude: Vec<webauthn_rs::prelude::CredentialID> = existing
        .iter()
        .filter_map(|model| parse_passkey(model).ok().map(|p| p.cred_id().clone()))
        .collect();

    let (options, registration) = state
        .webauthn
        .start_passkey_registration(
            webauthn_user_id(auth_session.user.id),
            &auth_session.user.email,
            &auth_session.user.display_name,
            Some(exclude),
        )
        .map_err(webauthn_error)?;
    let state_json = serde_json::to_value(&registration)
        .map_err(|e| ApiError::Internal(anyhow::anyhow!("encode passkey challenge: {e}")))?;
    let challenge_token = create_challenge(
        &state.db,
        auth_session.user.id,
        CHALLENGE_PASSKEY_REGISTER,
        Some(state_json),
    )
    .await?;

    Ok(Json(json!({
        "challenge_token": challenge_token,
        "options": options,
    })))
}

/// Complete passkey registration and store the credential.
pub async fn passkey_register_finish(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Json(payload): Json<PasskeyRegisterFinishRequest>,
) -> ApiResult<Response> {
    reject_guest(&auth_session)?;
    let challenge = load_challenge(
        &state.db,
        &payload.challenge_token,
        CHALLENGE_PASSKEY_REGISTER,
    )
    .await?;
    if challenge.user_id != auth_session.user.id {
        return Err(ApiError::Unauthorized);
    }
    let registration_json = challenge
        .state
        .clone()
        .ok_or_else(|| ApiError::Internal(anyhow::anyhow!("empty passkey challenge state")))?;
    let registration: PasskeyRegistration = serde_json::from_value(registration_json)
        .map_err(|e| ApiError::Internal(anyhow::anyhow!("invalid passkey challenge state: {e}")))?;
    let credential: RegisterPublicKeyCredential =
        serde_json::from_value(payload.credential).map_err(webauthn_error)?;

    let passkey = state
        .webauthn
        .finish_passkey_registration(&credential, &registration)
        .map_err(webauthn_error)?;
    let credential_id = credential_id_key(passkey.cred_id());

    let duplicate = user_passkey::Entity::find()
        .filter(user_passkey::Column::CredentialId.eq(&credential_id))
        .one(&state.db)
        .await?;
    if duplicate.is_some() {
        fail_challenge(&state.db, challenge).await?;
        return Err(ApiError::Conflict(
            "passkey is already registered".to_owned(),
        ));
    }

    let name = payload
        .name
        .unwrap_or_else(|| "Passkey".to_owned())
        .trim()
        .to_owned();
    let name = if name.is_empty() {
        "Passkey".to_owned()
    } else if name.len() > 60 {
        return Err(ApiError::Validation(
            "passkey name must be at most 60 characters".to_owned(),
        ));
    } else {
        name
    };
    let passkey_json = serde_json::to_value(&passkey)
        .map_err(|e| ApiError::Internal(anyhow::anyhow!("encode passkey: {e}")))?;

    let txn = state.db.begin().await?;
    let passkey_id = next_id();
    let now = now();
    user_passkey::ActiveModel {
        id: Set(passkey_id),
        user_id: Set(auth_session.user.id),
        name: Set(name.clone()),
        credential_id: Set(credential_id),
        passkey: Set(passkey_json),
        created_at: Set(now),
        last_used_at: Set(None),
    }
    .insert(&txn)
    .await?;
    auth_challenge::Entity::delete_many()
        .filter(auth_challenge::Column::Id.eq(challenge.id))
        .exec(&txn)
        .await?;
    audit(
        &txn,
        None,
        Some(auth_session.user.id),
        "auth.passkey_registered",
        Some(passkey_id.to_string()),
        json!({ "name": name }),
    )
    .await;
    txn.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(json!({
            "passkey": {
                "id": passkey_id.to_string(),
                "name": name,
                "created_at": now,
                "last_used_at": Value::Null,
            }
        })),
    )
        .into_response())
}

/// List the signed-in user's passkeys.
pub async fn list_passkeys(
    State(state): State<AppState>,
    auth_session: AuthSession,
) -> ApiResult<Json<Value>> {
    let passkeys = user_passkey::Entity::find()
        .filter(user_passkey::Column::UserId.eq(auth_session.user.id))
        .order_by_desc(user_passkey::Column::CreatedAt)
        .all(&state.db)
        .await?;
    let items: Vec<Value> = passkeys
        .into_iter()
        .map(|p| {
            json!({
                "id": p.id.to_string(),
                "name": p.name,
                "created_at": p.created_at,
                "last_used_at": p.last_used_at,
            })
        })
        .collect();
    Ok(Json(json!({ "passkeys": items })))
}

/// Remove a passkey belonging to the signed-in user.
pub async fn delete_passkey(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path(passkey_id): Path<i64>,
) -> ApiResult<Response> {
    reject_guest(&auth_session)?;
    let result = user_passkey::Entity::delete_many()
        .filter(user_passkey::Column::Id.eq(passkey_id))
        .filter(user_passkey::Column::UserId.eq(auth_session.user.id))
        .exec(&state.db)
        .await?;
    if result.rows_affected == 0 {
        return Err(ApiError::NotFound);
    }
    audit(
        &state.db,
        None,
        Some(auth_session.user.id),
        "auth.passkey_deleted",
        Some(passkey_id.to_string()),
        json!({}),
    )
    .await;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[derive(Debug, Deserialize)]
pub struct LoginOptionsRequest {
    pub email: String,
}

/// Public lookup of available sign-in methods for an email address.
pub async fn login_options(
    State(state): State<AppState>,
    Json(payload): Json<LoginOptionsRequest>,
) -> ApiResult<Json<Value>> {
    let email = managez_auth::normalize_email(&payload.email);
    let user = user::Entity::find()
        .filter(user::Column::Email.eq(&email))
        .one(&state.db)
        .await?;
    let passkey_available = match user {
        Some(user) if user.is_active => !user_passkey::Entity::find()
            .filter(user_passkey::Column::UserId.eq(user.id))
            .all(&state.db)
            .await?
            .is_empty(),
        _ => false,
    };
    Ok(Json(json!({ "passkey_available": passkey_available })))
}

#[derive(Debug, Deserialize)]
pub struct PasskeyLoginStartRequest {
    pub email: String,
}

/// Begin passkey login for an account.
pub async fn passkey_login_start(
    State(state): State<AppState>,
    Json(payload): Json<PasskeyLoginStartRequest>,
) -> ApiResult<Json<Value>> {
    let email = managez_auth::normalize_email(&payload.email);
    let user = user::Entity::find()
        .filter(user::Column::Email.eq(&email))
        .one(&state.db)
        .await?;
    let unavailable =
        || ApiError::Validation("no passkey is available for this account".to_owned());
    let user = user.ok_or_else(unavailable)?;
    if !user.is_active {
        return Err(ApiError::Unauthorized);
    }
    let models = user_passkey::Entity::find()
        .filter(user_passkey::Column::UserId.eq(user.id))
        .all(&state.db)
        .await?;
    if models.is_empty() {
        return Err(unavailable());
    }
    let passkeys: Vec<Passkey> = models
        .iter()
        .map(parse_passkey)
        .collect::<ApiResult<Vec<_>>>()?;

    let (options, authentication) = state
        .webauthn
        .start_passkey_authentication(&passkeys)
        .map_err(webauthn_error)?;
    let state_json = serde_json::to_value(&authentication)
        .map_err(|e| ApiError::Internal(anyhow::anyhow!("encode passkey challenge: {e}")))?;
    let challenge_token = create_challenge(
        &state.db,
        user.id,
        CHALLENGE_PASSKEY_LOGIN,
        Some(state_json),
    )
    .await?;

    Ok(Json(json!({
        "challenge_token": challenge_token,
        "options": options,
    })))
}

#[derive(Debug, Deserialize)]
pub struct PasskeyLoginFinishRequest {
    pub challenge_token: String,
    pub credential: Value,
}

/// Complete passkey login and issue a session cookie.
pub async fn passkey_login_finish(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<PasskeyLoginFinishRequest>,
) -> ApiResult<Response> {
    let challenge =
        load_challenge(&state.db, &payload.challenge_token, CHALLENGE_PASSKEY_LOGIN).await?;
    let user = user::Entity::find_by_id(challenge.user_id)
        .one(&state.db)
        .await?
        .ok_or(ApiError::Unauthorized)?;
    if !user.is_active {
        return Err(ApiError::Unauthorized);
    }
    crate::routes::auth_email::ensure_email_verified(&state, &user).await?;
    let authentication_json = challenge
        .state
        .clone()
        .ok_or_else(|| ApiError::Internal(anyhow::anyhow!("empty passkey challenge state")))?;
    let authentication: PasskeyAuthentication = serde_json::from_value(authentication_json)
        .map_err(|e| ApiError::Internal(anyhow::anyhow!("invalid passkey challenge state: {e}")))?;
    let credential: PublicKeyCredential =
        serde_json::from_value(payload.credential).map_err(webauthn_error)?;

    let auth_result = match state
        .webauthn
        .finish_passkey_authentication(&credential, &authentication)
    {
        Ok(result) => result,
        Err(err) => {
            fail_challenge(&state.db, challenge).await?;
            return Err(webauthn_error(err));
        }
    };
    let used_credential_id = credential_id_key(auth_result.cred_id());
    let model = user_passkey::Entity::find()
        .filter(user_passkey::Column::UserId.eq(user.id))
        .filter(user_passkey::Column::CredentialId.eq(&used_credential_id))
        .one(&state.db)
        .await?
        .ok_or(ApiError::Unauthorized)?;
    let mut passkey = parse_passkey(&model)?;
    let updated = passkey.update_credential(&auth_result);

    let txn = state.db.begin().await?;
    let mut active: user_passkey::ActiveModel = model.into();
    if updated == Some(true) {
        active.passkey = Set(serde_json::to_value(&passkey)
            .map_err(|e| ApiError::Internal(anyhow::anyhow!("encode passkey: {e}")))?);
    }
    active.last_used_at = Set(Some(now()));
    active.update(&txn).await?;
    auth_challenge::Entity::delete_many()
        .filter(auth_challenge::Column::Id.eq(challenge.id))
        .exec(&txn)
        .await?;

    let (ip, user_agent) = client_meta(&headers);
    let token =
        create_session(&txn, user.id, state.config.session_ttl_days, ip, user_agent).await?;
    audit(
        &txn,
        None,
        Some(user.id),
        "auth.login",
        Some(user.id.to_string()),
        json!({ "method": "passkey" }),
    )
    .await;
    txn.commit().await?;

    let cookie = build_session_cookie(
        &token,
        state.config.session_ttl_days * 86_400,
        state.config.cookie_secure,
    );
    let user_response = UserResponse::load(&state.db, &user).await?;
    Ok(with_session_cookie(
        StatusCode::OK,
        &json!({ "user": user_response }),
        cookie,
    ))
}
