//! Passkey (WebAuthn) registration and login endpoints.

use super::*;

pub(super) fn webauthn_user_id(user_id: i64) -> Uuid {
    Uuid::from_u128(user_id as u128)
}

pub(super) fn credential_id_key(cred_id: &webauthn_rs::prelude::CredentialID) -> String {
    match serde_json::to_value(cred_id) {
        Ok(Value::String(value)) => value,
        Ok(other) => other.to_string(),
        Err(_) => format!("{cred_id:?}"),
    }
}

pub(super) fn parse_passkey(model: &user_passkey::Model) -> ApiResult<Passkey> {
    serde_json::from_value::<Passkey>(model.passkey.clone())
        .map_err(|e| ApiError::Internal(anyhow::anyhow!("stored passkey is invalid: {e}")))
}

pub(super) fn webauthn_error(err: impl std::fmt::Display) -> ApiError {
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
    let email = crate::security::auth::normalize_email(&payload.email);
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
    let email = crate::security::auth::normalize_email(&payload.email);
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
