//! Password hashing, session token generation and input validation helpers.

use argon2::password_hash::{SaltString, rand_core::OsRng};
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rand::RngCore;
use sha2::{Digest, Sha256};
use thiserror::Error;

pub const MIN_PASSWORD_LEN: usize = 12;
pub const MAX_PASSWORD_LEN: usize = 256;

#[derive(Debug, Error)]
pub enum AuthError {
    #[error("password does not meet policy: {0}")]
    PasswordPolicy(String),
    #[error("failed to hash password")]
    Hash,
    #[error("invalid credentials")]
    InvalidCredentials,
}

/// Hash a password with Argon2id (PHC string format, random salt).
pub fn hash_password(password: &str) -> Result<String, AuthError> {
    validate_password(password)?;
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|_| AuthError::Hash)
}

/// Verify a password against a stored Argon2 PHC string.
/// Always returns the same error on mismatch to avoid leaking details.
pub fn verify_password(password: &str, stored_hash: &str) -> Result<(), AuthError> {
    let parsed = PasswordHash::new(stored_hash).map_err(|_| AuthError::InvalidCredentials)?;
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .map_err(|_| AuthError::InvalidCredentials)
}

pub fn validate_password(password: &str) -> Result<(), AuthError> {
    if password.len() < MIN_PASSWORD_LEN {
        return Err(AuthError::PasswordPolicy(format!(
            "must be at least {MIN_PASSWORD_LEN} characters"
        )));
    }
    if password.len() > MAX_PASSWORD_LEN {
        return Err(AuthError::PasswordPolicy(format!(
            "must be at most {MAX_PASSWORD_LEN} characters"
        )));
    }
    Ok(())
}

/// Generate a high-entropy opaque session token (256 bits, URL-safe).
pub fn generate_session_token() -> String {
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

/// Hash a session token for storage. Tokens are random 256-bit values, so a
/// fast cryptographic hash is appropriate (unlike user passwords).
pub fn hash_session_token(token: &str) -> String {
    let digest = Sha256::digest(token.as_bytes());
    hex::encode(digest)
}

/// Alias used for agent/enrollment tokens; same entropy and encoding as sessions.
pub fn generate_opaque_token() -> String {
    generate_session_token()
}

pub fn hash_opaque_token(token: &str) -> String {
    hash_session_token(token)
}

const RECOVERY_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

/// Generate a human-friendly one-time recovery code (10 base32-ish characters,
/// formatted as XXXXX-XXXXX).
pub fn generate_recovery_code() -> String {
    let mut bytes = [0u8; 10];
    OsRng.fill_bytes(&mut bytes);
    let mut code = String::with_capacity(11);
    for (index, byte) in bytes.iter().enumerate() {
        if index == 5 {
            code.push('-');
        }
        code.push(RECOVERY_ALPHABET[(*byte as usize) % RECOVERY_ALPHABET.len()] as char);
    }
    code
}

/// Normalize a recovery code for comparison (uppercase, without separators).
pub fn normalize_recovery_code(code: &str) -> String {
    code.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

/// Normalize an email address for storage and lookup.
pub fn normalize_email(email: &str) -> String {
    email.trim().to_ascii_lowercase()
}

/// Minimal email sanity check; real verification is out of scope for now.
pub fn is_valid_email(email: &str) -> bool {
    let email = email.trim();
    if email.len() > 254 || email.contains(char::is_whitespace) {
        return false;
    }
    match email.split_once('@') {
        Some((local, domain)) => {
            !local.is_empty()
                && !domain.is_empty()
                && domain.contains('.')
                && !domain.starts_with('.')
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_and_verify_roundtrip() {
        let hash = hash_password("correct horse battery staple").unwrap();
        assert!(hash.starts_with("$argon2"));
        assert!(verify_password("correct horse battery staple", &hash).is_ok());
        assert!(verify_password("wrong password 123", &hash).is_err());
    }

    #[test]
    fn rejects_short_password() {
        assert!(matches!(
            hash_password("short"),
            Err(AuthError::PasswordPolicy(_))
        ));
    }

    #[test]
    fn session_tokens_are_unique_and_hashable() {
        let a = generate_session_token();
        let b = generate_session_token();
        assert_ne!(a, b);
        assert_eq!(hash_session_token(&a), hash_session_token(&a));
        assert_eq!(hash_session_token(&a).len(), 64);
    }

    #[test]
    fn email_validation() {
        assert!(is_valid_email("User@Example.com"));
        assert!(!is_valid_email("not-an-email"));
        assert_eq!(normalize_email("  User@Example.COM "), "user@example.com");
    }
}
