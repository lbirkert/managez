use lettre::message::Mailbox;
use lettre::transport::smtp::authentication::Credentials;
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};

use crate::config::Config;
use crate::settings::{MailSettings, ServerSettings};

pub fn app_base_url(config: &Config, settings: &ServerSettings) -> String {
    if !settings.app_url.is_empty() {
        return settings.app_url.trim_end_matches('/').to_owned();
    }
    if let Some(url) = config
        .public_url
        .as_deref()
        .filter(|url| !url.is_empty())
        .or_else(|| config.allowed_origins.first().map(String::as_str))
    {
        return url.trim_end_matches('/').to_owned();
    }
    "http://localhost:5173".to_owned()
}

pub async fn send_mail(
    config: &Config,
    settings: &ServerSettings,
    to: &str,
    subject: &str,
    body: &str,
) -> Result<(), String> {
    let mail = &settings.mail;
    if !mail.enabled {
        return Err("mail is not configured".to_owned());
    }
    build_mailer(mail)?
        .send(build_message(mail, to, subject, body)?)
        .await
        .map_err(|e| format!("failed to send mail: {e}"))?;
    let _ = config;
    Ok(())
}

fn build_mailer(mail: &MailSettings) -> Result<AsyncSmtpTransport<Tokio1Executor>, String> {
    let mut builder = match mail.security.as_str() {
        "tls" => AsyncSmtpTransport::<Tokio1Executor>::relay(&mail.host)
            .map_err(|e| format!("invalid SMTP host: {e}"))?
            .port(mail.port),
        "none" => {
            AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&mail.host).port(mail.port)
        }
        _ => AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&mail.host)
            .map_err(|e| format!("invalid SMTP host: {e}"))?
            .port(mail.port),
    };
    if !mail.username.is_empty() {
        builder = builder.credentials(Credentials::new(
            mail.username.clone(),
            mail.password.clone(),
        ));
    }
    Ok(builder.build())
}

fn build_message(
    mail: &MailSettings,
    to: &str,
    subject: &str,
    body: &str,
) -> Result<Message, String> {
    let from: Mailbox = if mail.from_name.is_empty() {
        mail.from_email
            .parse()
            .map_err(|e| format!("invalid sender address: {e}"))?
    } else {
        format!("{} <{}>", mail.from_name, mail.from_email)
            .parse()
            .map_err(|e| format!("invalid sender address: {e}"))?
    };
    let to: Mailbox = to
        .parse()
        .map_err(|e| format!("invalid recipient address: {e}"))?;
    Message::builder()
        .from(from)
        .to(to)
        .subject(subject)
        .body(body.to_owned())
        .map_err(|e| format!("failed to build mail: {e}"))
}

pub fn verification_body(base_url: &str, token: &str) -> String {
    format!(
        "Welcome to managez!\n\nVerify your email address by opening this link:\n{base_url}/verify-email/{token}\n\nIf you did not create an account, you can ignore this message.\n"
    )
}

pub fn password_reset_body(base_url: &str, token: &str) -> String {
    format!(
        "A password reset was requested for your managez account.\n\nOpen this link to choose a new password:\n{base_url}/reset-password/{token}\n\nThe link expires in 60 minutes. If you did not request this, you can ignore this message.\n"
    )
}

pub fn invitation_body(
    base_url: &str,
    token: &str,
    project_name: &str,
    inviter_name: &str,
) -> String {
    format!(
        "{inviter_name} invited you to join the project \"{project_name}\" on managez.\n\nOpen this link to accept the invitation:\n{base_url}/invite/{token}\n\nThe link expires in 7 days.\n"
    )
}
