pub mod audit;
pub mod audit_middleware;
pub mod batch_53_implementations;
pub mod body_redact;
pub mod client_ip;
pub mod content_type;
pub mod cors;
pub mod csrf;
#[cfg(test)]
mod resolve_market_tests;
#[cfg(test)]
mod cancel_market_tests;
#[cfg(test)]
mod api_key_auth_tests;
#[cfg(test)]
mod shutdown_tests;
pub mod blockchain;
pub mod cache;
pub mod compression;
pub mod config;
pub mod correlation;
pub mod db;
pub mod email;
pub mod handlers;
pub mod idempotency;
pub mod metrics;
pub mod migrations;
pub mod newsletter;
pub mod pagination;
pub mod rate_limit;
pub mod security;
pub mod shutdown;
pub mod tracing_config;
pub mod validation;
pub mod versioning;
pub mod openapi_spec;

// Re-export AppState so integration tests can construct it.
pub use crate::app_state::AppState;

mod app_state {
    use crate::{
        audit::AuditLogger,
        blockchain::BlockchainClient,
        cache::RedisCache,
        config::Config,
        db::Database,
        email::{queue::EmailQueue, service::EmailService, webhook::WebhookHandler},
        metrics::Metrics,
        newsletter::IpRateLimiter,
    };

    #[derive(Clone)]
    pub struct AppState {
        pub config: Config,
        pub cache: RedisCache,
        pub db: Database,
        pub blockchain: BlockchainClient,
        pub metrics: Metrics,
        pub newsletter_rate_limiter: IpRateLimiter,
        pub email_service: EmailService,
        pub email_queue: EmailQueue,
        pub webhook_handler: WebhookHandler,
        pub audit_logger: AuditLogger,
    }
}

use axum::{routing::get, Router};

/// Builds the application router.
///
/// The body-size limit is read once from `config` (which is loaded at startup)
/// and the body-size middleware is layered exactly once on the router.
pub fn build_router(state: AppState) -> Router {
    // Read the body-size limit once at startup from the centralised config.
    let body_size_limit = state.config.body_size_limit;

    let router = Router::new()
        .route("/health", get(handlers::health::health_check))
        .with_state(state);

    // Apply the body-size middleware exactly once, using the startup-loaded limit.
    compression::apply_body_size_limit(router, body_size_limit)
}

#[cfg(test)]
mod router_wiring_tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;

    /// Builds a router through the public assembly function and asserts that the
    /// `/health` route is registered and answers with 200.
    #[tokio::test]
    async fn health_route_is_registered() {
        let state = crate::test_support::build_test_state().await;
        let app = build_router(state);

        let response = app
            .oneshot(
                Request::builder()
                    .uri("/health")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
    }

    /// Unknown routes must still be rejected with 404, proving the router is
    /// wired through `build_router` rather than a catch-all handler.
    #[tokio::test]
    async fn unknown_route_returns_not_found() {
        let state = crate::test_support::build_test_state().await;
        let app = build_router(state);

        let response = app
            .oneshot(
                Request::builder()
                    .uri("/definitely-not-a-route")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }
}

#[cfg(test)]
mod lib_exports_tests {
    /// Asserts a module path resolves to a real item, so removing or renaming
    /// the module breaks compilation of this test module.
    macro_rules! assert_module_exported {
        ($($module:path),+ $(,)?) => {
            $(
                #[allow(unused_imports)]
                use $module as _;
            )+
        };
    }

    assert_module_exported!(
        crate::audit,
        crate::audit_middleware,
        crate::batch_53_implementations,
        crate::body_redact,
        crate::client_ip,
        crate::content_type,
        crate::cors,
        crate::csrf,
        crate::blockchain,
        crate::cache,
        crate::compression,
        crate::config,
        crate::correlation,
        crate::db,
        crate::email,
        crate::handlers,
        crate::idempotency,
        crate::metrics,
        crate::migrations,
        crate::newsletter,
        crate::pagination,
        crate::rate_limit,
        crate::security,
        crate::shutdown,
        crate::tracing_config,
        crate::validation,
        crate::versioning,
        crate::openapi_spec,
    );

    #[test]
    fn public_modules_are_exported() {
        // The imports above are compile-time assertions; this test documents
        // that the crate root exposes its public modules.
        assert_module_exported!(crate::audit, crate::handlers, crate::openapi_spec);
    }

    #[test]
    fn app_state_is_reexported() {
        fn assert_state<T>() {}
        assert_state::<crate::AppState>();
    }

    #[test]
    fn build_router_is_exported() {
        let _: fn(crate::AppState) -> axum::Router = crate::build_router;
    }

    /// Feature-gated modules must compile under their expected feature flags.
    #[cfg(feature = "redis-integration")]
    #[test]
    fn redis_integration_feature_compiles() {
        assert_module_exported!(crate::cache, crate::db);
    }
}