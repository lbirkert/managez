# managez-email

MJML email templates and rendering helpers used by the managez server. Templates live in `templates/` and are compiled into the binary; callers pass contextual values (links, names, tokens) and receive a subject plus plain-text and HTML bodies.

- `src/lib.rs` — template rendering, parameter escaping and typed email builders
- `templates/verify_email.mjml` — account email verification
- `templates/password_reset.mjml` — password reset request
- `templates/project_invitation.mjml` — project invitation
- `templates/test_email.mjml` — server configuration test message

The HTML templates use the black-and-white managez theme and embed the logo from `apps/web/static/logo-email.png`, served by the server at `/logo-email.png`.
