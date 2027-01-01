use std::sync::Arc;

use axum::extract::DefaultBodyLimit;
use axum::{routing::get, Router};
use tower_http::cors::{AllowHeaders, AllowMethods, AllowOrigin, CorsLayer};

use crate::routes;
use crate::settings::Settings;
use crate::state::AppState;

pub fn build_app(_settings: &Settings, state: Arc<AppState>) -> Router {
    let cors = CorsLayer::new()
        // Mirrored rather than "*" so the browser may send the refresh cookie;
        // only /auth reads it, and only from our own frontend.
        .allow_origin(AllowOrigin::mirror_request())
        .allow_methods(AllowMethods::mirror_request())
        .allow_headers(AllowHeaders::mirror_request())
        .allow_credentials(true);

    let auth_router = routes::auth::router()
        .merge(routes::oauth::router())
        .layer(axum::middleware::from_fn(crate::session_cookie::middleware));

    Router::new()
        .route("/health", get(health))
        .nest("/auth", auth_router)
        .nest("/introductions", routes::introductions::router())
        .nest("/pitches", routes::pitches::router())
        .nest("/pools", routes::pools::router())
        .nest("/profile", routes::profile::router())
        .nest("/founder-extras", routes::founder_extras::router())
        .nest("/startup", routes::matches::router())
        .nest("/investor-profile", routes::investor_profile::router())
        .nest("/connector-profile", routes::connector_profile::router())
        .nest("/connections", routes::connections::router())
        .nest("/waitlist", routes::waitlist::router())
        .nest("/subscriptions", routes::subscriptions::router())
        .nest("/commerce", routes::commerce::router())
        .nest("/uploads", routes::uploads::router())
        .nest("/deck-requests", routes::deck_requests::router())
        .nest("/hello-triage", routes::hello_triage::router())
        .route("/files/:name", get(routes::uploads::serve_file))
        .nest("/angel-score", routes::angel_score::router())
        .nest("/readiness", routes::readiness::router())
        .merge(routes::mcp::router())
        .merge(routes::mcp_auth::router())
        .nest("/kevin", routes::kevin::router())
        .nest("/push", crate::push::router())
        .nest("/kevin-matches", routes::kevin_matches::router())
        .nest("/next-step", routes::next_step::router())
        .nest("/match-page", routes::match_page::router())
        .nest("/linkedin", crate::linkedin::router())
        .nest("/company-checks", crate::company_checks::router())
        .nest("/cron", routes::kevin_learning::router())
        .nest("/api/admin", routes::admin::router())
        .nest("/whatsapp", routes::whatsapp::router())
        .nest("/calls", routes::calls::router())
        .nest("/integrations/notetaker", routes::notetaker_connections::router())
        .nest("/deals", routes::deals::router())
        .nest("/investment-memos", routes::investment_memos::router())
        .nest("/messages", routes::messages::router())
        .nest("/api/founders", routes::weekly_matches::router())
        .nest("/unsubscribe", routes::unsubscribe::router())
        .nest("/outside-intro", routes::outside_intro::router())
        .nest("/reach-out", routes::reach_out::router())
        .nest("/firm-claim", routes::firm_claim::router())
        .nest("/internal/email-ignore", routes::email_ignore::router())
        .nest("/ratings", routes::ratings::router())
        .nest("/reviewer-accounts", routes::reviewer_accounts::router())
        .nest("/deck-views", routes::deck_views::router())
        .layer(axum::middleware::from_fn(crate::input::strip_nul))
        .layer(cors)
        .layer(axum::middleware::from_fn_with_state(state.clone(), security_headers))
        .layer(DefaultBodyLimit::max(55 * 1024 * 1024))
        .with_state(state)
}

/// CORS stays open for token requests (MCP and other tools), but only our
/// own frontend may send cookies: for any other Origin the credentials
/// header is dropped, so browsers refuse credentialed requests from it.
/// Also sets the basic security headers on every API response.
async fn security_headers(
    axum::extract::State(state): axum::extract::State<Arc<AppState>>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::http::{header, HeaderValue};
    let own_origin = crate::session_cookie::origin_allowed(&state, req.headers());
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    if !own_origin {
        h.remove(header::ACCESS_CONTROL_ALLOW_CREDENTIALS);
    }
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    h.insert(header::REFERRER_POLICY, HeaderValue::from_static("strict-origin-when-cross-origin"));
    h.insert(
        header::STRICT_TRANSPORT_SECURITY,
        HeaderValue::from_static("max-age=63072000; includeSubDomains"),
    );
    res
}

async fn health() -> &'static str {
    "ok"
}
