use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

mod app;
mod auth;
mod ai;
mod ai_budget;
mod angel_method;
mod alerts;
mod channel;
mod investor_score;
mod cleanup;
mod company_checks;
mod compliance;
mod contact_enrich;
mod contact_type;
mod cost;
mod deck_store;
mod domains;
mod countries;
mod criteria;
mod match_criteria;
mod crypto;
mod email;
mod email_check;
mod identity;
mod inbound;
mod input;
mod kevin_context;
mod linkedin;
mod outside_founders;
mod outside_investors;
mod logo;
mod monid;
mod spend_console;
mod match_reason;
mod memory;
mod net;
mod plan_prices;
mod push;
mod rate_limit;
mod routes; // Routers composed in `app::build_app` (e.g. `.nest("/kevin", routes::kevin::router())`).
mod session_cookie;
mod settings;
mod state;
mod voice;

#[tokio::main]
async fn main() {
    // Local runs only. On KVM2 systemd supplies the env file; there a `.env`
    // lookup walks up from /root/kevin_metatron_dev to /root/.env and fills
    // whatever .env.dev lacks with production values.
    #[cfg(debug_assertions)]
    let _ = dotenvy::dotenv();
    tracing_subscriber::registry()
        .with(tracing_subscriber::EnvFilter::new(
            std::env::var("RUST_LOG").unwrap_or_else(|_| "backend=debug,axum=info".into()),
        ))
        .with(tracing_subscriber::fmt::layer())
        .init();

    let settings = settings::Settings::from_env().expect("valid settings");
    let shared_state = state::AppState::initialise(&settings)
        .await
        .expect("state init");

    let app = app::build_app(&settings, shared_state.clone());
    cleanup::start_cleanup_task(shared_state.clone());
    email_check::start_task(shared_state.clone());
    routes::hello_triage::start_digest_task(shared_state.clone());
    routes::uploads::start_deck_text_backfill(shared_state.clone());
    routes::notetaker_connections::start_notetaker_sync_task(shared_state.clone());
    spend_console::start_task(shared_state.clone());
    if let Err(e) = match_reason::tidy_saved(&shared_state.db).await {
        tracing::warn!("match reasons not tidied: {e}");
    }
    routes::outside_email::start_task(shared_state.clone());

    let port = settings.port;
    let addr = std::net::SocketAddr::from(([0, 0, 0, 0], port));
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("bind listen address");
    tracing::info!("listening on {}", addr);
    axum::serve(listener, app).await.expect("server error");
}
