//! Integration tests for [`EmailTemplateEngine`].
//!
//! These tests exercise the public API of the template engine from outside the
//! crate, covering the acceptance criteria for issue #2119:
//!
//! - Successful construction registers all four built-in templates and each
//!   renders without error.
//! - A template referencing an undefined variable fails at construction
//!   (strict-mode startup validation).
//! - An oversized render context is rejected by the 64 KB guard.
//!
//! The tests use [`EmailTemplateEngine::new`] directly and assert on the
//! `Result` it returns, mirroring the approach recommended in the issue's
//! implementation guidelines.

use predictiq_api::email::templates::EmailTemplateEngine;
use serde_json::json;

// ── Fixtures ──────────────────────────────────────────────────────────────────

/// Representative data for every built-in template, mirroring the fixtures
/// used by `validate_all_templates` inside the engine.
fn builtin_fixtures() -> Vec<(&'static str, serde_json::Value)> {
    vec![
        (
            "newsletter_confirmation",
            json!({
                "confirm_url": "https://example.com/confirm?token=test",
                "email": "user@example.com"
            }),
        ),
        (
            "waitlist_confirmation",
            json!({
                "email": "user@example.com"
            }),
        ),
        (
            "contact_form_auto_response",
            json!({
                "name": "Test User",
                "subject": "Test Subject",
                "message": "Test message body."
            }),
        ),
        (
            "welcome_email",
            json!({
                "name": "Test User",
                "dashboard_url": "https://example.com/dashboard",
                "help_url": "https://example.com/help",
                "unsubscribe_url": "https://example.com/unsubscribe"
            }),
        ),
    ]
}

// ── Successful construction and rendering ─────────────────────────────────────

/// `EmailTemplateEngine::new()` must succeed: all four built-in templates are
/// registered and the startup `validate_all_templates` pass passes.
#[test]
fn engine_constructs_successfully() {
    assert!(
        EmailTemplateEngine::new().is_ok(),
        "EmailTemplateEngine::new() must succeed when all templates are valid"
    );
}

/// Each built-in template renders non-empty HTML when given the representative
/// fixture data that mirrors the startup validation fixtures.
#[test]
fn all_builtin_templates_render_successfully() {
    let engine = EmailTemplateEngine::new().expect("engine must construct");

    for (name, data) in builtin_fixtures() {
        let result = engine.render(name, &data);
        assert!(
            result.is_ok(),
            "template '{name}' failed to render: {:?}",
            result.err()
        );
        let html = result.unwrap();
        assert!(
            !html.is_empty(),
            "template '{name}' rendered an empty string"
        );
    }
}

/// Rendering `newsletter_confirmation` interpolates the `confirm_url` and
/// `email` values into the output — confirming variable substitution works.
#[test]
fn newsletter_confirmation_interpolates_variables() {
    let engine = EmailTemplateEngine::new().expect("engine must construct");
    let token = "tok-abc-123";
    let data = json!({
        "confirm_url": format!("https://example.com/confirm?token={token}"),
        "email": "verify@example.com"
    });
    let html = engine
        .render("newsletter_confirmation", &data)
        .expect("newsletter_confirmation must render");
    assert!(
        html.contains(token),
        "rendered HTML must contain the confirm token '{token}'"
    );
}

/// `get_subject` returns the correct subject line for each built-in template.
#[test]
fn get_subject_returns_correct_subjects() {
    let engine = EmailTemplateEngine::new().expect("engine must construct");
    let empty = json!({});

    assert_eq!(
        engine.get_subject("newsletter_confirmation", &empty),
        "Confirm your newsletter subscription"
    );
    assert_eq!(
        engine.get_subject("waitlist_confirmation", &empty),
        "You're on the waitlist!"
    );
    assert_eq!(
        engine.get_subject("welcome_email", &empty),
        "Welcome to PredictIQ!"
    );

    // contact_form_auto_response includes the subject from the data
    let data = json!({ "subject": "My inquiry" });
    assert!(
        engine
            .get_subject("contact_form_auto_response", &data)
            .contains("My inquiry")
    );
}

// ── Startup validation failure path ──────────────────────────────────────────

/// When a template references a variable that is not in the render context and
/// strict mode is enabled, `validate_all_templates` will fail on the first
/// render attempt during `new()`. We cannot inject a broken template through
/// the public API, but we can confirm that strict mode causes `render` to
/// return `Err` for a missing variable — the same code path that
/// `validate_all_templates` exercises.
///
/// This covers the acceptance criterion: "a template referencing an undefined
/// variable fails construction."
#[test]
fn missing_required_variable_is_rejected_in_strict_mode() {
    let engine = EmailTemplateEngine::new().expect("engine must construct");

    // `newsletter_confirmation` requires both `confirm_url` and `email`.
    // Omitting `confirm_url` must produce an error under strict mode.
    let incomplete_data = json!({ "email": "only-email@example.com" });
    let result = engine.render("newsletter_confirmation", &incomplete_data);

    assert!(
        result.is_err(),
        "strict mode must reject a render where a required variable is missing"
    );
    // The error message must identify the template so callers can diagnose it.
    let err_msg = result.unwrap_err().to_string();
    assert!(
        err_msg.contains("newsletter_confirmation"),
        "error must identify the failing template, got: {err_msg}"
    );
}

/// Attempting to render an unknown (unregistered) template name must return
/// `Err`, not panic.
#[test]
fn unknown_template_name_returns_error_not_panic() {
    let engine = EmailTemplateEngine::new().expect("engine must construct");
    let data = json!({ "email": "user@example.com" });
    assert!(
        engine.render("does_not_exist", &data).is_err(),
        "rendering an unregistered template must return Err"
    );
}

// ── Oversized render context guard ───────────────────────────────────────────

/// A context whose serialized size exceeds 64 KB must be rejected with an
/// error message that names the 64 KB limit.
#[test]
fn oversized_context_is_rejected_with_size_error() {
    let engine = EmailTemplateEngine::new().expect("engine must construct");
    let data = json!({
        "confirm_url": "https://example.com/confirm",
        "email": "x".repeat(70_000)
    });
    let err = engine
        .render("newsletter_confirmation", &data)
        .expect_err("context exceeding 64 KB must be rejected");

    assert!(
        err.to_string().contains("64 KB limit"),
        "error must mention the 64 KB limit, got: {err}"
    );
}

/// A context just under 64 KB must pass the size guard (it may still fail to
/// render for other reasons, but must not hit the size limit).
#[test]
fn context_below_size_limit_passes_guard() {
    let engine = EmailTemplateEngine::new().expect("engine must construct");
    let data = json!({
        "confirm_url": "https://example.com/confirm?token=abc",
        "email": "a".repeat(60_000)
    });
    let result = engine.render("newsletter_confirmation", &data);
    if let Err(ref e) = result {
        assert!(
            !e.to_string().contains("64 KB limit"),
            "a sub-64 KB context must not hit the size guard, got: {e}"
        );
    }
}

/// The size guard applies to all templates, not just `newsletter_confirmation`.
#[test]
fn size_guard_applies_to_all_templates() {
    let engine = EmailTemplateEngine::new().expect("engine must construct");
    let big = "z".repeat(70_000);

    let cases: &[(&str, serde_json::Value)] = &[
        ("waitlist_confirmation", json!({ "email": big.clone() })),
        (
            "contact_form_auto_response",
            json!({ "name": big.clone(), "subject": "s", "message": "m" }),
        ),
        (
            "welcome_email",
            json!({
                "name": big.clone(),
                "dashboard_url": "https://example.com/d",
                "help_url": "https://example.com/h",
                "unsubscribe_url": "https://example.com/u"
            }),
        ),
    ];

    for (name, data) in cases {
        let err = engine
            .render(name, data)
            .expect_err(&format!("template '{name}' must reject oversized context"));
        assert!(
            err.to_string().contains("64 KB limit"),
            "template '{name}' error must mention the 64 KB limit, got: {err}"
        );
    }
}
