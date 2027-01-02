//! MJML email templates for managez.
//!
//! Templates are kept as `.mjml` files and compiled into the binary. Callers
//! provide contextual values such as action links and display names; the crate
//! safely substitutes them, renders the MJML document and returns a subject with
//! both plain-text and HTML bodies.

use mrml::prelude::render::RenderOptions;
use thiserror::Error;

const VERIFY_EMAIL_TEMPLATE: &str = include_str!("../templates/verify_email.mjml");
const PASSWORD_RESET_TEMPLATE: &str = include_str!("../templates/password_reset.mjml");
const PROJECT_INVITATION_TEMPLATE: &str = include_str!("../templates/project_invitation.mjml");
const TEST_EMAIL_TEMPLATE: &str = include_str!("../templates/test_email.mjml");

/// A fully rendered email ready to be sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedEmail {
    pub subject: String,
    pub text: String,
    pub html: String,
}

/// Input for the account email verification message.
#[derive(Debug, Clone, Copy)]
pub struct VerifyEmail<'a> {
    pub base_url: &'a str,
    pub token: &'a str,
    pub display_name: &'a str,
}

/// Input for the password reset message.
#[derive(Debug, Clone, Copy)]
pub struct PasswordResetEmail<'a> {
    pub base_url: &'a str,
    pub token: &'a str,
    pub display_name: &'a str,
}

/// Input for a project invitation message.
#[derive(Debug, Clone, Copy)]
pub struct ProjectInvitationEmail<'a> {
    pub base_url: &'a str,
    pub token: &'a str,
    pub project_name: &'a str,
    pub inviter_name: &'a str,
}

#[derive(Debug, Error)]
pub enum EmailRenderError {
    #[error("unknown email template placeholder: {0}")]
    UnknownPlaceholder(String),
    #[error("failed to parse MJML template: {0}")]
    Parse(String),
    #[error("failed to render MJML template: {0}")]
    Render(String),
}

/// Builds the email verification message.
pub fn verify_email(input: VerifyEmail<'_>) -> Result<RenderedEmail, EmailRenderError> {
    let display_name = greeting_name(input.display_name);
    let action_url = action_url(input.base_url, "/verify-email", input.token);
    let logo_url = email_logo_url(input.base_url);
    let subject = "Verify your managez email address".to_owned();
    let text = format!(
        "Hi {display_name},\n\nWelcome to managez! Confirm your email address to finish setting up your account.\n\nVerify your email:\n{action_url}\n\nThis link expires in 24 hours.\n\nIf you didn't create a managez account, you can safely ignore this email.\n"
    );
    render_template(
        VERIFY_EMAIL_TEMPLATE,
        &[
            ("display_name", &escape_html(display_name)),
            ("action_url", &escape_html(&action_url)),
            ("logo_url", &escape_html(&logo_url)),
        ],
        subject,
        text,
    )
}

/// Builds the password reset message.
pub fn password_reset(input: PasswordResetEmail<'_>) -> Result<RenderedEmail, EmailRenderError> {
    let display_name = greeting_name(input.display_name);
    let action_url = action_url(input.base_url, "/reset-password", input.token);
    let logo_url = email_logo_url(input.base_url);
    let subject = "Reset your managez password".to_owned();
    let text = format!(
        "Hi {display_name},\n\nWe received a request to reset the password for your managez account. Open this link to choose a new password:\n{action_url}\n\nThis link expires in 60 minutes.\n\nIf you didn't request a password reset, you can ignore this email. Your password won't change until you follow the link above.\n"
    );
    render_template(
        PASSWORD_RESET_TEMPLATE,
        &[
            ("display_name", &escape_html(display_name)),
            ("action_url", &escape_html(&action_url)),
            ("logo_url", &escape_html(&logo_url)),
        ],
        subject,
        text,
    )
}

/// Builds the project invitation message.
pub fn project_invitation(
    input: ProjectInvitationEmail<'_>,
) -> Result<RenderedEmail, EmailRenderError> {
    let action_url = action_url(input.base_url, "/invite", input.token);
    let logo_url = email_logo_url(input.base_url);
    let subject = format!("You've been invited to {}", input.project_name);
    let text = format!(
        "Hello,\n\n{} invited you to join the project \"{}\" on managez.\n\nAccept the invitation:\n{action_url}\n\nThis invitation expires in 7 days.\n\nIf you weren't expecting this invitation, you can safely ignore this email.\n",
        input.inviter_name, input.project_name
    );
    render_template(
        PROJECT_INVITATION_TEMPLATE,
        &[
            ("project_name", &escape_html(input.project_name)),
            ("inviter_name", &escape_html(input.inviter_name)),
            ("action_url", &escape_html(&action_url)),
            ("logo_url", &escape_html(&logo_url)),
        ],
        subject,
        text,
    )
}

/// Builds a test message used by the server configuration page.
pub fn test_email(base_url: &str) -> Result<RenderedEmail, EmailRenderError> {
    let base_url = base_url.trim_end_matches('/');
    let logo_url = format!("{base_url}/logo-email.png");
    let subject = "managez test email".to_owned();
    let text = format!(
        "Hi,\n\nThis is a test message from your managez server. Mail is configured correctly.\n\nOpen managez:\n{base_url}\n\nThis message was sent from your managez server configuration page.\n"
    );
    render_template(
        TEST_EMAIL_TEMPLATE,
        &[
            ("base_url", &escape_html(base_url)),
            ("logo_url", &escape_html(&logo_url)),
        ],
        subject,
        text,
    )
}

fn greeting_name(display_name: &str) -> &str {
    let trimmed = display_name.trim();
    if trimmed.is_empty() { "there" } else { trimmed }
}

fn action_url(base_url: &str, path: &str, token: &str) -> String {
    format!("{}{}/{}", base_url.trim_end_matches('/'), path, token)
}

fn email_logo_url(base_url: &str) -> String {
    format!("{}/logo-email.png", base_url.trim_end_matches('/'))
}

fn escape_html(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            _ => escaped.push(ch),
        }
    }
    escaped
}

fn fill_template(template: &str, params: &[(&str, &str)]) -> Result<String, EmailRenderError> {
    let mut output = String::with_capacity(template.len() + 128);
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        output.push_str(&rest[..start]);
        let after_start = &rest[start + 2..];
        let Some(end) = after_start.find("}}") else {
            return Err(EmailRenderError::UnknownPlaceholder(
                after_start.trim().to_owned(),
            ));
        };
        let key = after_start[..end].trim();
        let value = params
            .iter()
            .find_map(|(name, value)| (*name == key).then_some(*value))
            .ok_or_else(|| EmailRenderError::UnknownPlaceholder(key.to_owned()))?;
        output.push_str(value);
        rest = &after_start[end + 2..];
    }
    output.push_str(rest);
    Ok(output)
}

fn render_template(
    template: &str,
    params: &[(&str, &str)],
    subject: String,
    text: String,
) -> Result<RenderedEmail, EmailRenderError> {
    let filled = fill_template(template, params)?;
    let parsed = mrml::parse(&filled).map_err(|err| EmailRenderError::Parse(err.to_string()))?;
    let html = parsed
        .element
        .render(&RenderOptions::default())
        .map_err(|err| EmailRenderError::Render(err.to_string()))?;
    Ok(RenderedEmail {
        subject,
        text,
        html,
    })
}

#[cfg(test)]
fn assert_rendered(email: &RenderedEmail, expected_subject: &str) {
    assert_eq!(email.subject, expected_subject);
    assert!(email.html.starts_with("<!doctype html>"));
    assert!(email.html.contains("/logo-email.png"));
    assert!(
        !email.html.contains("{{}"),
        "unresolved placeholder in HTML"
    );
    assert!(!email.text.contains("{{"), "unresolved placeholder in text");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_verification_email() {
        let email = verify_email(VerifyEmail {
            base_url: "https://managez.example/",
            token: "abc123",
            display_name: "Alice",
        })
        .unwrap();
        assert_rendered(&email, "Verify your managez email address");
        assert!(email.text.contains("Hi Alice,"));
        assert!(
            email
                .text
                .contains("https://managez.example/verify-email/abc123")
        );
        assert!(
            email
                .html
                .contains("https://managez.example/verify-email/abc123")
        );
        assert!(email.html.contains("Hi Alice,"));
    }

    #[test]
    fn renders_password_reset_email_and_falls_back_to_generic_greeting() {
        let email = password_reset(PasswordResetEmail {
            base_url: "https://managez.example",
            token: "reset-token",
            display_name: "  ",
        })
        .unwrap();
        assert_rendered(&email, "Reset your managez password");
        assert!(email.text.contains("Hi there,"));
        assert!(
            email
                .text
                .contains("https://managez.example/reset-password/reset-token")
        );
        assert!(
            email
                .html
                .contains("https://managez.example/reset-password/reset-token")
        );
    }

    #[test]
    fn renders_project_invitation_email() {
        let email = project_invitation(ProjectInvitationEmail {
            base_url: "https://managez.example",
            token: "invite-token",
            project_name: "Home Lab",
            inviter_name: "Bob",
        })
        .unwrap();
        assert_rendered(&email, "You've been invited to Home Lab");
        assert!(
            email
                .text
                .contains("Bob invited you to join the project \"Home Lab\"")
        );
        assert!(
            email
                .text
                .contains("https://managez.example/invite/invite-token")
        );
        assert!(
            email
                .html
                .contains("https://managez.example/invite/invite-token")
        );
        assert!(email.html.contains("<strong>Home Lab</strong>"));
    }

    #[test]
    fn renders_test_email() {
        let email = test_email("https://managez.example/").unwrap();
        assert_rendered(&email, "managez test email");
        assert!(email.text.contains("https://managez.example"));
        assert!(email.html.contains("https://managez.example"));
    }

    #[test]
    fn escapes_user_supplied_values() {
        let email = project_invitation(ProjectInvitationEmail {
            base_url: "https://managez.example",
            token: "tok",
            project_name: "<script>alert('x')</script> & \"friends\"",
            inviter_name: "A <b> & B",
        })
        .unwrap();
        assert!(!email.html.contains("<script>"));
        assert!(!email.html.contains("<b>"));
        assert!(email.html.contains("&lt;script&gt;"));
        assert!(email.html.contains("A &lt;b&gt; &amp; B"));
        assert!(
            email.html.contains(
                "&lt;script&gt;alert(&#39;x&#39;)&lt;/script&gt; &amp; &quot;friends&quot;"
            )
        );
    }

    #[test]
    fn templates_parse_without_warnings() {
        for (name, template) in [
            ("verify_email", VERIFY_EMAIL_TEMPLATE),
            ("password_reset", PASSWORD_RESET_TEMPLATE),
            ("project_invitation", PROJECT_INVITATION_TEMPLATE),
            ("test_email", TEST_EMAIL_TEMPLATE),
        ] {
            let parsed = mrml::parse(template).unwrap();
            assert!(
                parsed.warnings.is_empty(),
                "{name} template produced warnings: {:?}",
                parsed.warnings
            );
        }
    }

    #[test]
    fn rejects_unknown_placeholders() {
        let err = fill_template("<mjml>{{missing}}</mjml>", &[]).unwrap_err();
        assert!(matches!(err, EmailRenderError::UnknownPlaceholder(key) if key == "missing"));
    }
}
