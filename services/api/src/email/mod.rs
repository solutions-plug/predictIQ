pub mod queue;
pub mod service;
pub mod templates;
pub mod types;
pub mod webhook;

pub use service::EmailService;
pub use types::*;

#[cfg(test)]
mod tests {
    use crate::email::types::{
        EmailAttachment, EmailMessage, EmailProvider, EmailResult, EmailStatus,
    };
    use crate::email::EmailService;

    #[test]
    fn email_service_is_constructible_through_public_path() {
        let service = EmailService::new();
        assert!(service.is_ok());
    }

    #[test]
    fn public_types_module_exposes_expected_structs() {
        // Verify the re-exported types are reachable through the public path
        // and can be named/constructed without external dependencies.
        let _message = EmailMessage {
            to: vec!["recipient@example.com".to_string()],
            from: "sender@example.com".to_string(),
            subject: "Test Subject".to_string(),
            body: "Test Body".to_string(),
            html: None,
            attachments: Vec::<EmailAttachment>::new(),
        };

        let _status = EmailStatus::Pending;
        let _provider = EmailProvider::Smtp;
        let _result: Option<EmailResult> = None;
    }
}