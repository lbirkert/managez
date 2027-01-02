use lettre::message::{Mailbox, MultiPart};
use lettre::transport::smtp::authentication::Credentials;
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use managez_email::RenderedEmail;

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
    email: &RenderedEmail,
) -> Result<(), String> {
    let mail = &settings.mail;
    if !mail.enabled {
        return Err("mail is not configured".to_owned());
    }
    build_mailer(mail)?
        .send(build_message(mail, to, email)?)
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

fn build_message(mail: &MailSettings, to: &str, email: &RenderedEmail) -> Result<Message, String> {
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
        .subject(&email.subject)
        .multipart(MultiPart::alternative_plain_html(
            email.text.clone(),
            email.html.clone(),
        ))
        .map_err(|e| format!("failed to build mail: {e}"))
}
