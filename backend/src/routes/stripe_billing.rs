//! Stripe Billing: Checkout for new subscriptions, the customer portal for
//! changes and cancellation, and a webhook that mirrors the subscription onto
//! the user (plan, billing period, status, period end). `is_basic` / `is_pro`
//! follow from those columns via the `sync_is_*` triggers.
//!
//! Prices live in Stripe and are found by lookup key, e.g. `basic_monthly_usd`.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use axum::{Json, Router};
use axum_extra::{
    headers::{authorization::Bearer, Authorization},
    TypedHeader,
};
use hmac::{Hmac, Mac};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::Sha256;
use uuid::Uuid;

use crate::identity::require_user;
use crate::routes::commerce::require_payments_enabled;
use crate::state::AppState;

type ApiError = (StatusCode, Json<Value>);

const STRIPE_API: &str = "https://api.stripe.com/v1";
/// Reject webhook events signed more than this many seconds ago.
const SIGNATURE_TOLERANCE_SECS: i64 = 300;

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/checkout", post(create_checkout))
        .route("/portal", post(create_portal))
        .route("/webhook", post(webhook))
}

fn err(status: StatusCode, msg: &str) -> ApiError {
    (status, Json(json!({ "error": msg })))
}

fn secret_key(state: &AppState) -> Result<&str, ApiError> {
    state
        .stripe_secret_key
        .as_deref()
        .ok_or_else(|| err(StatusCode::SERVICE_UNAVAILABLE, "Payments are not configured."))
}

/// Form-encoded call to the Stripe API; returns the JSON body or Stripe's error message.
async fn stripe_call(
    state: &AppState,
    method: reqwest::Method,
    path: &str,
    form: &[(&str, String)],
) -> Result<Value, ApiError> {
    let key = secret_key(state)?;
    let url = format!("{STRIPE_API}/{path}");
    let req = state.http_client.request(method.clone(), &url).basic_auth(key, Some(""));
    let req = if method == reqwest::Method::GET { req.query(form) } else { req.form(form) };
    let res = req.send().await.map_err(|e| {
        tracing::error!("stripe {path}: request failed: {e}");
        err(StatusCode::BAD_GATEWAY, "Could not reach the payment provider.")
    })?;
    let ok = res.status().is_success();
    let body: Value = res.json().await.unwrap_or(Value::Null);
    if !ok {
        let msg = body["error"]["message"].as_str().unwrap_or("Payment provider error.");
        tracing::warn!("stripe {path}: {msg}");
        return Err(err(StatusCode::BAD_GATEWAY, msg));
    }
    Ok(body)
}

/// Stripe says the object doesn't exist. Not when it exists in the other
/// mode (test/live): that means our key is wrong, not that nothing is billed.
fn is_gone(error: &ApiError) -> bool {
    let msg = error.1["error"].as_str().unwrap_or("");
    msg.starts_with("No such") && !msg.contains("similar object exists")
}

/// Ends every subscription this user could still be charged for, right away.
/// Call before an account's deletion is committed, and keep the account if
/// this fails: afterwards nothing links the user to the Stripe customer.
pub(crate) async fn cancel_all_subscriptions(state: &AppState, user_id: Uuid) -> Result<(), String> {
    let ids: Option<(Option<String>, Option<String>)> =
        sqlx::query_as("SELECT stripe_customer_id, stripe_subscription_id FROM users WHERE id = $1")
            .bind(user_id)
            .fetch_optional(&state.db)
            .await
            .map_err(|e| e.to_string())?;
    let Some((customer, known)) = ids else { return Ok(()) };

    // Ask Stripe rather than trust our copy: a webhook may have been missed.
    // Without a status filter it lists everything that isn't cancelled.
    let mut open: Vec<String> = Vec::new();
    if let Some(customer) = customer {
        let form = [("customer", customer), ("limit", "100".to_string())];
        match stripe_call(state, reqwest::Method::GET, "subscriptions", &form).await {
            Ok(list) => {
                let subs = list["data"].as_array().ok_or("unexpected answer from Stripe")?;
                open.extend(subs.iter().filter_map(|s| s["id"].as_str().map(str::to_string)));
            }
            Err(e) if is_gone(&e) => {}
            Err(e) => return Err(e.1["error"].to_string()),
        }
    } else if let Some(known) = known {
        open.push(known);
    }

    for id in open {
        match stripe_call(state, reqwest::Method::DELETE, &format!("subscriptions/{id}"), &[]).await {
            Ok(_) => tracing::info!("stripe: cancelled {id}, account {user_id} is being deleted"),
            Err(e) if is_gone(&e) => {}
            Err(e) => return Err(e.1["error"].to_string()),
        }
    }
    Ok(())
}

fn role_path(role: &str) -> &'static str {
    match role {
        "INVESTOR" => "/investor",
        "INTERMEDIARY" => "/connector",
        _ => "/startup",
    }
}

#[derive(Deserialize)]
struct CheckoutBody {
    plan: String,
    billing: String,
    currency: String,
    /// Dashboard page to go back to once the plan is active, e.g. `/startup/profile`.
    #[serde(default)]
    return_to: Option<String>,
}

/// Only a path inside the user's own dashboard, made of plain path characters.
fn safe_return_path(raw: Option<&str>, role_base: &str) -> Option<String> {
    let p = raw?.trim();
    let inside = p == role_base || p.starts_with(&format!("{role_base}/"));
    let plain = p.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_')) && !p.contains("//");
    (inside && plain).then(|| p.to_string())
}

async fn create_checkout(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Json(body): Json<CheckoutBody>,
) -> Result<Json<Value>, ApiError> {
    require_payments_enabled(&state)?;
    let user = require_user(&state, bearer.token())
        .await
        .map_err(|(s, m)| err(s, &m))?;
    // Connector plans come later.
    if user.role != "STARTUP" && user.role != "INVESTOR" {
        return Err(err(StatusCode::FORBIDDEN, "Paid plans are for founders and investors."));
    }

    let plan = body.plan.trim().to_ascii_lowercase();
    let billing = body.billing.trim().to_ascii_lowercase();
    let currency = body.currency.trim().to_ascii_lowercase();
    if !matches!(plan.as_str(), "basic" | "pro")
        || !matches!(billing.as_str(), "monthly" | "annual")
        || !matches!(currency.as_str(), "usd" | "eur")
    {
        return Err(err(StatusCode::BAD_REQUEST, "Unknown plan, billing period or currency."));
    }

    let (email, customer_id, subscription_id, status): (String, Option<String>, Option<String>, Option<String>) =
        sqlx::query_as(
            "SELECT email, stripe_customer_id, stripe_subscription_id, subscription_status FROM users WHERE id = $1",
        )
        .bind(user.id)
        .fetch_one(&state.db)
        .await
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "internal error"))?;

    // Existing subscribers change plan in the customer portal, not a second checkout.
    if subscription_id.is_some() && status.as_deref() == Some("active") {
        return Err(err(StatusCode::CONFLICT, "You already have a plan. Use Manage billing to change it."));
    }

    let lookup_key = format!("{plan}_{billing}_{currency}");
    let prices = stripe_call(
        &state,
        reqwest::Method::GET,
        "prices",
        &[("lookup_keys[]", lookup_key.clone()), ("active", "true".into())],
    )
    .await?;
    let price_id = prices["data"][0]["id"]
        .as_str()
        .ok_or_else(|| {
            tracing::error!("stripe: no active price for lookup key {lookup_key}");
            err(StatusCode::SERVICE_UNAVAILABLE, "That plan isn't available right now.")
        })?
        .to_string();

    let customer_id = match customer_id {
        Some(id) => id,
        None => {
            let customer = stripe_call(
                &state,
                reqwest::Method::POST,
                "customers",
                &[("email", email.clone()), ("metadata[user_id]", user.id.to_string())],
            )
            .await?;
            let id = customer["id"]
                .as_str()
                .ok_or_else(|| err(StatusCode::BAD_GATEWAY, "Payment provider error."))?
                .to_string();
            sqlx::query("UPDATE users SET stripe_customer_id = $1 WHERE id = $2")
                .bind(&id)
                .bind(user.id)
                .execute(&state.db)
                .await
                .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "internal error"))?;
            id
        }
    };

    let settings_url = format!(
        "{}{}/settings/subscription",
        crate::email::frontend_url(),
        role_path(&user.role)
    );
    // Checkout started from the upgrade popup goes back to the page it was
    // opened on; the rest go back to the subscription page.
    let back = safe_return_path(body.return_to.as_deref(), role_path(&user.role))
        .map(|p| format!("{}{p}", crate::email::frontend_url()));
    // `?upgraded=<plan>`: the app waits for that plan to switch on, then
    // shows what it unlocks.
    let success_url = format!("{}?upgraded={plan}", back.as_deref().unwrap_or(&settings_url));
    let cancel_url = back.unwrap_or_else(|| settings_url.clone());
    let session = stripe_call(
        &state,
        reqwest::Method::POST,
        "checkout/sessions",
        &[
            ("mode", "subscription".into()),
            ("customer", customer_id),
            ("line_items[0][price]", price_id),
            ("line_items[0][quantity]", "1".into()),
            // Charge the currency the user picked, at our own EUR/USD price:
            // no Stripe conversion (it added 4% and showed €9.67 for $9.99).
            ("adaptive_pricing[enabled]", "false".into()),
            ("client_reference_id", user.id.to_string()),
            ("subscription_data[metadata][user_id]", user.id.to_string()),
            ("success_url", success_url),
            ("cancel_url", cancel_url),
        ],
    )
    .await?;
    let url = session["url"]
        .as_str()
        .ok_or_else(|| err(StatusCode::BAD_GATEWAY, "Payment provider error."))?;
    Ok(Json(json!({ "url": url })))
}

#[derive(Deserialize)]
struct PortalBody {
    /// With plan + billing, the portal opens straight on confirming that change
    /// (e.g. Basic -> Pro); otherwise it opens on the overview.
    plan: Option<String>,
    billing: Option<String>,
}

async fn create_portal(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    body: Option<Json<PortalBody>>,
) -> Result<Json<Value>, ApiError> {
    let user = require_user(&state, bearer.token())
        .await
        .map_err(|(s, m)| err(s, &m))?;
    let (customer_id, subscription_id): (Option<String>, Option<String>) =
        sqlx::query_as("SELECT stripe_customer_id, stripe_subscription_id FROM users WHERE id = $1")
            .bind(user.id)
            .fetch_one(&state.db)
            .await
            .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "internal error"))?;
    let customer_id =
        customer_id.ok_or_else(|| err(StatusCode::NOT_FOUND, "No billing account yet."))?;

    let return_url = format!(
        "{}{}/settings/subscription",
        crate::email::frontend_url(),
        role_path(&user.role)
    );
    let mut form = vec![("customer", customer_id), ("return_url", return_url.clone())];

    let change = body.as_ref().and_then(|Json(b)| {
        let plan = b.plan.as_deref()?.trim().to_ascii_lowercase();
        let billing = b.billing.as_deref()?.trim().to_ascii_lowercase();
        (matches!(plan.as_str(), "basic" | "pro") && matches!(billing.as_str(), "monthly" | "annual"))
            .then_some((plan, billing))
    });
    if let (Some((plan, billing)), Some(sub_id)) = (change, subscription_id) {
        require_payments_enabled(&state)?;
        // Stay in the subscription's own currency; Stripe can't switch it mid-subscription.
        let sub = stripe_call(&state, reqwest::Method::GET, &format!("subscriptions/{sub_id}"), &[]).await?;
        let item = &sub["items"]["data"][0];
        let item_id = item["id"].as_str().unwrap_or("").to_string();
        let currency = item["price"]["currency"].as_str().unwrap_or("usd").to_string();
        let lookup_key = format!("{plan}_{billing}_{currency}");
        let prices = stripe_call(
            &state,
            reqwest::Method::GET,
            "prices",
            &[("lookup_keys[]", lookup_key.clone()), ("active", "true".into())],
        )
        .await?;
        let price_id = prices["data"][0]["id"].as_str().unwrap_or("").to_string();
        if item_id.is_empty() || price_id.is_empty() {
            tracing::error!("stripe portal: cannot build plan change to {lookup_key}");
            return Err(err(StatusCode::SERVICE_UNAVAILABLE, "That plan isn't available right now."));
        }
        form.extend([
            ("flow_data[type]", "subscription_update_confirm".to_string()),
            ("flow_data[subscription_update_confirm][subscription]", sub_id),
            ("flow_data[subscription_update_confirm][items][0][id]", item_id),
            ("flow_data[subscription_update_confirm][items][0][price]", price_id),
            ("flow_data[after_completion][type]", "redirect".to_string()),
            ("flow_data[after_completion][redirect][return_url]", format!("{return_url}?upgraded={plan}")),
        ]);
    }

    let session = stripe_call(&state, reqwest::Method::POST, "billing_portal/sessions", &form).await?;
    let url = session["url"]
        .as_str()
        .ok_or_else(|| err(StatusCode::BAD_GATEWAY, "Payment provider error."))?;
    Ok(Json(json!({ "url": url })))
}

/// Checks the `Stripe-Signature` header (`t=…,v1=…`) against the raw body.
fn signature_ok(secret: &str, header: &str, payload: &[u8]) -> bool {
    let mut timestamp = None;
    let mut signatures = Vec::new();
    for part in header.split(',') {
        match part.split_once('=') {
            Some(("t", t)) => timestamp = t.parse::<i64>().ok(),
            Some(("v1", sig)) => signatures.push(sig),
            _ => {}
        }
    }
    let Some(t) = timestamp else { return false };
    if (chrono::Utc::now().timestamp() - t).abs() > SIGNATURE_TOLERANCE_SECS {
        return false;
    }
    signatures.iter().any(|sig| {
        let Ok(expected) = hex::decode(sig) else { return false };
        let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(secret.as_bytes()) else { return false };
        mac.update(t.to_string().as_bytes());
        mac.update(b".");
        mac.update(payload);
        mac.verify_slice(&expected).is_ok()
    })
}

async fn webhook(State(state): State<Arc<AppState>>, headers: HeaderMap, body: Bytes) -> StatusCode {
    let Some(secret) = state.stripe_webhook_secret.as_deref() else {
        tracing::error!("stripe webhook: STRIPE_WEBHOOK_SECRET not set");
        return StatusCode::SERVICE_UNAVAILABLE;
    };
    let header = headers
        .get("stripe-signature")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !signature_ok(secret, header, &body) {
        tracing::warn!("stripe webhook: bad signature");
        return StatusCode::BAD_REQUEST;
    }
    let Ok(event) = serde_json::from_slice::<Value>(&body) else {
        return StatusCode::BAD_REQUEST;
    };
    let kind = event["type"].as_str().unwrap_or("");
    let object = &event["data"]["object"];

    let result = match kind {
        "customer.subscription.created"
        | "customer.subscription.updated"
        | "customer.subscription.deleted" => sync_subscription(&state, object).await,
        "invoice.paid" => record_invoice(&state, object).await,
        "invoice.payment_failed" => payment_failed(&state, object).await,
        _ => Ok(()),
    };
    match result {
        Ok(()) => StatusCode::OK,
        Err(e) => {
            // Stripe retries non-2xx responses, so a transient failure heals itself.
            tracing::error!("stripe webhook {kind}: {e}");
            StatusCode::INTERNAL_SERVER_ERROR
        }
    }
}

/// Finds our user for a Stripe object: subscription metadata first, then the customer id.
async fn user_for(state: &AppState, user_id: Option<&str>, customer: &str) -> Result<Option<Uuid>, String> {
    if let Some(id) = user_id.and_then(|s| Uuid::parse_str(s).ok()) {
        return Ok(Some(id));
    }
    sqlx::query_scalar("SELECT id FROM users WHERE stripe_customer_id = $1")
        .bind(customer)
        .fetch_optional(&state.db)
        .await
        .map_err(|e| e.to_string())
}

/// `basic_monthly_usd` -> ("basic", "monthly").
fn plan_from_lookup_key(key: &str) -> Option<(&'static str, &'static str)> {
    let mut parts = key.split('_');
    let plan = match parts.next()? {
        "basic" => "basic",
        "pro" => "pro",
        _ => return None,
    };
    let billing = match parts.next()? {
        "monthly" => "monthly",
        "annual" => "annual",
        _ => return None,
    };
    Some((plan, billing))
}

/// Plan and billing of a Stripe price: its lookup key, or else its
/// `plan`/`billing` metadata. Lookup keys move to the new price when prices
/// change, so subscribers still on an old price are only known by metadata
/// (every price carries it; /root/stripe_setup.sh sets it).
fn plan_from_price(price: &Value) -> Option<(&'static str, &'static str)> {
    if let Some(found) = price["lookup_key"].as_str().and_then(plan_from_lookup_key) {
        return Some(found);
    }
    let meta = &price["metadata"];
    let key = format!(
        "{}_{}",
        meta["plan"].as_str().unwrap_or(""),
        meta["billing"].as_str().unwrap_or("")
    );
    plan_from_lookup_key(&key)
}

/// Whether a second active subscription replaces the saved one: a higher plan,
/// or the same plan paid for longer.
fn takes_over(saved: (&str, i64), new: (&str, i64)) -> bool {
    let rank = |p: &str| match p {
        "pro" => 2,
        "basic" => 1,
        _ => 0,
    };
    (rank(new.0), new.1) > (rank(saved.0), saved.1)
}

/// The best subscription still running besides the one that just ended.
fn best_other<'a>(subs: &'a [Value], ended: &str) -> Option<&'a Value> {
    let worth = |s: &Value| {
        let item = &s["items"]["data"][0];
        let end = s["current_period_end"].as_i64().or_else(|| item["current_period_end"].as_i64()).unwrap_or(0);
        plan_from_price(&item["price"]).map(|(p, _)| (p == "pro", end))
    };
    subs.iter()
        .filter(|s| s["id"].as_str() != Some(ended))
        .filter(|s| matches!(s["status"].as_str(), Some("active" | "trialing" | "past_due")))
        .filter(|s| worth(s).is_some())
        .max_by_key(|s| worth(s))
}

async fn sync_subscription(state: &AppState, sub: &Value) -> Result<(), String> {
    let sub_id = sub["id"].as_str().ok_or("subscription without id")?;
    let customer = sub["customer"].as_str().unwrap_or("");
    let Some(user_id) = user_for(state, sub["metadata"]["user_id"].as_str(), customer).await? else {
        tracing::warn!("stripe: subscription {sub_id} has no matching user");
        return Ok(());
    };

    let item = &sub["items"]["data"][0];
    let Some((plan, billing)) = plan_from_price(&item["price"]) else {
        let price_id = item["price"]["id"].as_str().unwrap_or("");
        tracing::error!("stripe: subscription {sub_id} has price {price_id} with no plan (no lookup key or plan/billing metadata)");
        return Ok(());
    };
    // Newer API versions put the period end on the item.
    let period_end = sub["current_period_end"]
        .as_i64()
        .or_else(|| item["current_period_end"].as_i64())
        .ok_or("subscription without period end")?;
    // Past-due keeps access until the period ends while Stripe retries the card.
    let status = match sub["status"].as_str().unwrap_or("") {
        "active" | "trialing" | "past_due" => "active",
        "incomplete" => return Ok(()),
        _ => "inactive",
    };
    // Newer API versions cancel with `cancel_at` instead of the flag.
    let cancel_at_period_end = sub["cancel_at_period_end"].as_bool().unwrap_or(false) || sub["cancel_at"].as_i64().is_some();
    let ends_at = sub["cancel_at"].as_i64().unwrap_or(period_end);

    // Someone can have two subscriptions. The saved one stays in charge until
    // it ends or a better one arrives; when it ends, the other one takes over.
    let saved: Option<(Option<String>, Option<String>, Option<String>, Option<f64>)> = sqlx::query_as(
        "SELECT stripe_subscription_id, subscription_plan, subscription_status, EXTRACT(EPOCH FROM subscription_period_end)::float8
           FROM users WHERE id = $1",
    )
    .bind(user_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| e.to_string())?;
    if let Some((Some(saved_id), Some(saved_plan), Some(saved_status), saved_end)) = &saved {
        if saved_id != sub_id
            && saved_status == "active"
            && !(status == "active" && takes_over((saved_plan, saved_end.unwrap_or(0.0) as i64), (plan, period_end)))
        {
            tracing::info!("stripe: user {user_id} keeps {saved_id}; {sub_id} ({plan}, {status}) doesn't change the plan");
            return Ok(());
        }
    }
    if status == "inactive" && !customer.is_empty() {
        let others = stripe_call(state, reqwest::Method::GET, "subscriptions", &[("customer", customer.to_string()), ("limit", "20".into())])
            .await
            .map_err(|_| format!("could not look up other subscriptions of {customer}"))?;
        if let Some(other) = others["data"].as_array().and_then(|l| best_other(l, sub_id)) {
            tracing::info!("stripe: {sub_id} ended, user {user_id} carries on with {}", other["id"]);
            // The ended one must not hold on to the account.
            sqlx::query("UPDATE users SET stripe_subscription_id = $2 WHERE id = $1")
                .bind(user_id)
                .bind(other["id"].as_str())
                .execute(&state.db)
                .await
                .map_err(|e| e.to_string())?;
            return Box::pin(sync_subscription(state, other)).await;
        }
    }

    // The row lock makes Stripe's near-simultaneous created/updated events
    // queue up, so only one of them sees the plan change and emails.
    let before: Option<(Option<String>, Option<String>, String, String, bool)> = sqlx::query_as(
        "WITH old AS (
             SELECT subscription_plan, subscription_status, COALESCE(cancel_at_period_end, false) AS cancelling
               FROM users WHERE id = $8 FOR UPDATE
         )
         UPDATE users
         SET subscription_plan = $1, subscription_tier = $2, subscription_status = $3,
             subscription_period_end = to_timestamp($4), cancel_at_period_end = $5,
             pending_downgrade_to = NULL,
             stripe_subscription_id = $6, stripe_customer_id = COALESCE(stripe_customer_id, $7)
         FROM old
         WHERE id = $8
         RETURNING old.subscription_plan, old.subscription_status, COALESCE(users.email, ''), users.role::text, old.cancelling",
    )
    .bind(plan)
    .bind(billing)
    .bind(status)
    .bind(period_end as f64)
    .bind(cancel_at_period_end)
    .bind(sub_id)
    .bind(customer)
    .bind(user_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| e.to_string())?;
    tracing::info!("stripe: user {user_id} -> {plan} {billing} {status}");

    let Some((old_plan, old_status, email_to, role, was_cancelling)) = before else {
        return Ok(());
    };
    let was_paid = old_status.as_deref() == Some("active")
        && matches!(old_plan.as_deref(), Some("basic") | Some("pro"));
    if status == "active" && (!was_paid || old_plan.as_deref() != Some(plan)) {
        let renews = chrono::DateTime::from_timestamp(period_end, 0)
            .map(|d| d.format("%-d %B %Y").to_string())
            .unwrap_or_default();
        let name = plan_name(plan);
        send_billing_email(
            state,
            &email_to,
            &format!("Welcome to metatron {name}"),
            &crate::email::plan_started_email_html(name, &plan_includes(state, &role, plan), &renews),
        )
        .await;
        let upgrade = !was_paid || (old_plan.as_deref() == Some("basic") && plan == "pro");
        let text = plan_started_chat(name, &plan_includes(state, &role, plan), &role, upgrade);
        let template = crate::channel::Template { name: "plan_started", params: vec![name.to_string()] };
        crate::channel::alert(state, user_id, &text, Some(template)).await;
    } else if status == "inactive" && was_paid {
        let name = plan_name(old_plan.as_deref().unwrap_or(plan));
        let base = match role.as_str() {
            "INVESTOR" => "/investor",
            "INTERMEDIARY" => "/connector",
            _ => "/startup",
        };
        send_billing_email(
            state,
            &email_to,
            &format!("Your metatron {name} plan has ended"),
            &crate::email::plan_ended_email_html(
                name,
                &plan_includes(state, &role, "free"),
                &format!("https://kevin.metatron.id{base}/settings/subscription"),
            ),
        )
        .await;
        let text = format!(
            "Your {name} plan has ended, so you're on Free now. You can pick a plan again any time: {}{base}/settings/subscription",
            crate::email::frontend_url()
        );
        crate::channel::alert(state, user_id, &text, None).await;
    } else if status == "active" && was_paid && cancel_at_period_end != was_cancelling {
        let name = plan_name(plan);
        let date = chrono::DateTime::from_timestamp(ends_at, 0)
            .map(|d| d.format("%-d %B %Y").to_string())
            .unwrap_or_default();
        let settings = format!("{}{}/settings/subscription", crate::email::frontend_url(), role_path(&role));
        if cancel_at_period_end {
            send_billing_email(
                state,
                &email_to,
                &format!("You've cancelled metatron {name}"),
                &crate::email::plan_cancelled_email_html(name, &date, &settings),
            )
            .await;
            let text = format!(
                "You've cancelled {name}. You keep it until {date}, then you're on Free. Changed your mind? You can keep it here: {settings}"
            );
            crate::channel::alert(state, user_id, &text, None).await;
        } else {
            let text = format!("Good to have you staying. {name} carries on and renews on {date}.");
            crate::channel::alert(state, user_id, &text, None).await;
        }
    }
    Ok(())
}

/// A renewal the card couldn't pay. Stripe retries and emails the customer
/// (when that's on in its settings); Kevin nudges once on the user's channel.
async fn payment_failed(state: &AppState, invoice: &Value) -> Result<(), String> {
    if invoice["billing_reason"].as_str() != Some("subscription_cycle") || invoice["attempt_count"].as_i64() != Some(1) {
        return Ok(());
    }
    let customer = invoice["customer"].as_str().unwrap_or("");
    let user_meta = invoice["subscription_details"]["metadata"]["user_id"]
        .as_str()
        .or_else(|| invoice["parent"]["subscription_details"]["metadata"]["user_id"].as_str());
    let Some(user_id) = user_for(state, user_meta, customer).await? else {
        return Ok(());
    };
    let (role, saved_plan): (String, Option<String>) = sqlx::query_as("SELECT role::text, subscription_plan FROM users WHERE id = $1")
        .bind(user_id)
        .fetch_one(&state.db)
        .await
        .map_err(|e| e.to_string())?;
    // Newer API versions don't put the lookup key on the line: the plan being
    // renewed is the one the account is on.
    let name = plan_name(
        plan_from_price(&invoice["lines"]["data"][0]["price"])
            .map(|(p, _)| p)
            .or(saved_plan.as_deref().filter(|p| matches!(*p, "basic" | "pro")))
            .unwrap_or("basic"),
    );
    let link = invoice["hosted_invoice_url"]
        .as_str()
        .map(str::to_string)
        .unwrap_or_else(|| format!("{}{}/settings/subscription", crate::email::frontend_url(), role_path(&role)));
    tracing::info!("stripe: renewal payment failed for user {user_id}");
    // Always by email: Kevin's alert below only reaches Telegram, or
    // WhatsApp within 23 hours of the user's last message.
    let email_to: Option<String> = sqlx::query_scalar("SELECT email FROM users WHERE id = $1")
        .bind(user_id)
        .fetch_optional(&state.db)
        .await
        .map_err(|e| e.to_string())?;
    if let Some(email_to) = email_to {
        send_billing_email(
            state,
            &email_to,
            &format!("Your metatron {name} renewal didn't go through"),
            &crate::email::payment_failed_email_html(name, &link),
        )
        .await;
    }
    let text = format!("Your card was declined when renewing {name}. Pay with another card here to keep it: {link}");
    crate::channel::alert(state, user_id, &text, None).await;
    Ok(())
}

fn plan_name(plan: &str) -> &'static str {
    match plan {
        "pro" => "Pro",
        "basic" => "Basic",
        _ => "Free",
    }
}

/// Kevin's message on WhatsApp/Telegram when a plan starts or changes.
fn plan_started_chat(name: &str, includes: &[String], role: &str, upgrade: bool) -> String {
    let list = includes.iter().map(|i| format!("• {i}")).collect::<Vec<_>>().join("\n");
    let ask = match (upgrade, role) {
        (true, "STARTUP") => "\n\nWant me to look for your best investor matches now?",
        (true, "INVESTOR") => "\n\nWant me to show you your best founder matches now?",
        _ => "",
    };
    format!("You're on {name} now. Here's what you get:\n\n{list}{ask}")
}

/// What a plan gives this role, from the limits the code enforces. Also
/// what Kevin tells someone who asks how to upgrade (kevin.rs).
pub(crate) fn plan_includes(state: &AppState, role: &str, plan: &str) -> Vec<String> {
    let per_week = |limit: i64, who: &str| {
        if limit <= 0 {
            format!("Unlimited {who} matches")
        } else if limit == 1 {
            format!("1 {who} match a week")
        } else {
            format!("{limit} {who} matches a week")
        }
    };
    let messages = match plan {
        "pro" => "Kevin on our most capable AI models, no daily message limit".to_string(),
        "basic" => "Kevin on stronger AI models, no daily message limit".to_string(),
        _ => "Kevin on fast AI models, daily limit".to_string(),
    };
    let paid = plan != "free";
    let voice = |plan: &str| {
        if plan == "free" { "1 voice reply from Kevin a week".to_string() } else { "Voice replies from Kevin".to_string() }
    };
    // Network search limits from mcp.rs search_network.
    let search_results = |plan: &str| match plan {
        "pro" => "50 search results".to_string(),
        "basic" => "20 search results with details".to_string(),
        _ => "5 search results".to_string(),
    };
    match role {
        "INVESTOR" => {
            let limit = match plan {
                "pro" => state.investor_match_limit_pro,
                "basic" => state.investor_match_limit_basic,
                _ => state.investor_match_limit_free,
            };
            let mut items = vec![per_week(limit, "founder"), messages, voice(plan)];
            if paid {
                items.push("Strong-match alerts".to_string());
            }
            items.push(search_results(plan));
            if paid {
                items.push("Kevin fills in your profile from your website or LinkedIn".to_string());
            }
            items
        }
        "INTERMEDIARY" => vec![messages],
        _ => {
            let limit = match plan {
                "pro" => state.match_limit_pro,
                "basic" => state.match_limit_basic,
                _ => state.match_limit_free,
            };
            let mut items = vec![per_week(limit, "investor"), messages, voice(plan)];
            if paid {
                items.push("Strong-match alerts".to_string());
            }
            items.push(search_results(plan));
            if paid {
                items.push("Kevin fills in your profile from your deck, website or LinkedIn".to_string());
                items.push("Full Angel Score breakdown".to_string());
            }
            items
        }
    }
}

/// billing@ only sends; replies go to hello@.
async fn send_billing_email(state: &AppState, to: &str, subject: &str, html: &str) {
    crate::email::send_email_with_headers(
        &state.http_client,
        state.resend_api_key.as_deref(),
        &state.billing_email_from,
        to,
        subject,
        html,
        json!({ "Reply-To": "hello@metatron.id" }),
    )
    .await;
}

/// What a paid invoice netted, for the AI budget (`ai_budget`): the amount
/// Stripe settled minus its fee and minus tax, in USD. Returns
/// (net_usd, fee, tax) with fee and tax in the invoice's own currency.
/// None if Stripe can't be asked; the budget then estimates from the amount.
async fn invoice_net(state: &AppState, invoice: &Value) -> Option<(f64, f64, f64)> {
    let id = invoice["id"].as_str()?;
    let cents = |v: &Value| v.as_i64().unwrap_or(0) as f64 / 100.0;
    let tax: f64 = invoice["total_taxes"]
        .as_array()
        .map(|t| t.iter().map(|x| cents(&x["amount"])).sum())
        .unwrap_or_else(|| cents(&invoice["tax"]));

    // The charge's balance transaction holds Stripe's fee and what settled.
    let full = stripe_call(state, reqwest::Method::GET, &format!("invoices/{id}"), &[("expand[]", "payments".to_string())])
        .await
        .ok()?;
    let bt = if let Some(pi) = full["payments"]["data"][0]["payment"]["payment_intent"].as_str() {
        stripe_call(
            state,
            reqwest::Method::GET,
            &format!("payment_intents/{pi}"),
            &[("expand[]", "latest_charge.balance_transaction".to_string())],
        )
        .await
        .ok()?["latest_charge"]["balance_transaction"]
            .clone()
    } else {
        let charge = full["charge"].as_str()?;
        stripe_call(state, reqwest::Method::GET, &format!("charges/{charge}"), &[("expand[]", "balance_transaction".to_string())])
            .await
            .ok()?["balance_transaction"]
            .clone()
    };
    let settled_currency = bt["currency"].as_str()?;
    let rate = bt["exchange_rate"].as_f64().unwrap_or(1.0);
    let net_settled = cents(&bt["net"]) - tax * rate;
    let fee = cents(&bt["fee"]) / rate;
    let net_usd = crate::ai_budget::to_usd(net_settled, settled_currency)?;
    Some((net_usd.max(0.0), fee, tax))
}

/// "annual" for anything longer than half a year.
fn billing_of_period(start: f64, end: f64) -> &'static str {
    if end - start > 183.0 * 86_400.0 { "annual" } else { "monthly" }
}

async fn record_invoice(state: &AppState, invoice: &Value) -> Result<(), String> {
    let invoice_id = invoice["id"].as_str().ok_or("invoice without id")?;
    let customer = invoice["customer"].as_str().unwrap_or("");
    let line = &invoice["lines"]["data"][0];
    let user_meta = invoice["subscription_details"]["metadata"]["user_id"]
        .as_str()
        .or_else(|| invoice["parent"]["subscription_details"]["metadata"]["user_id"].as_str());
    let Some(user_id) = user_for(state, user_meta, customer).await? else {
        tracing::warn!("stripe: invoice {invoice_id} has no matching user");
        return Ok(());
    };

    let amount = invoice["amount_paid"].as_i64().unwrap_or(0) as f64 / 100.0;
    let currency = invoice["currency"].as_str().unwrap_or("usd").to_ascii_uppercase();
    let start = line["period"]["start"].as_i64().unwrap_or(0) as f64;
    let end = line["period"]["end"].as_i64().unwrap_or(0) as f64;
    // Newer API versions don't put the lookup key on the line: go by the dates.
    let billing = plan_from_price(&line["price"]).map(|(_, b)| b).unwrap_or(billing_of_period(start, end));

    let net = invoice_net(state, invoice).await;
    if net.is_none() {
        tracing::warn!("stripe: invoice {invoice_id}: couldn't get the net amount; AI budget will estimate it");
    }
    sqlx::query(
        "INSERT INTO subscription_invoices (user_id, amount, currency, payment_method, tier, period_start, period_end, reference, net_usd, stripe_fee, tax)
         SELECT $1, $2::numeric, $3, 'stripe', $4, to_timestamp($5), to_timestamp($6), $7, $8::numeric, $9::numeric, $10::numeric
         WHERE NOT EXISTS (SELECT 1 FROM subscription_invoices WHERE reference = $7)",
    )
    .bind(user_id)
    .bind(amount)
    .bind(currency)
    .bind(billing)
    .bind(start)
    .bind(end)
    .bind(invoice_id)
    .bind(net.map(|n| n.0))
    .bind(net.map(|n| n.1))
    .bind(net.map(|n| n.2))
    .execute(&state.db)
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod two_subscriptions_tests {
    use super::{best_other, billing_of_period, takes_over};
    use serde_json::json;

    #[test]
    fn the_better_plan_stays() {
        assert!(takes_over(("basic", 100), ("pro", 50)));
        assert!(!takes_over(("pro", 50), ("basic", 100)));
        assert!(takes_over(("pro", 50), ("pro", 100)));
        assert!(!takes_over(("pro", 100), ("pro", 50)));
    }

    #[test]
    fn when_one_ends_the_other_running_one_is_found() {
        let sub = |id: &str, status: &str, key: &str, end: i64| json!({ "id": id, "status": status, "items": { "data": [{ "current_period_end": end, "price": { "lookup_key": key } }] } });
        let all = [sub("old", "canceled", "pro_monthly_eur", 9), sub("b", "active", "basic_annual_eur", 90), sub("p", "past_due", "pro_monthly_eur", 20), sub("x", "active", "", 99)];
        assert_eq!(best_other(&all, "old").unwrap()["id"], "p");
        assert_eq!(best_other(&all[..2], "old").unwrap()["id"], "b");
        assert!(best_other(&all[..1], "old").is_none());
        assert!(best_other(&all[1..2], "b").is_none());
    }

    #[test]
    fn a_year_is_annual() {
        assert_eq!(billing_of_period(0.0, 365.0 * 86_400.0), "annual");
        assert_eq!(billing_of_period(0.0, 31.0 * 86_400.0), "monthly");
    }
}

#[cfg(test)]
mod is_gone_tests {
    use super::{err, is_gone, StatusCode};

    #[test]
    fn only_when_stripe_has_no_such_object() {
        let gone = |m: &str| is_gone(&err(StatusCode::BAD_GATEWAY, m));
        assert!(gone("No such customer: 'cus_1'"));
        assert!(!gone("No such customer: 'cus_1'; a similar object exists in live mode, but a test mode key was used."));
        assert!(!gone("Could not reach the payment provider."));
        assert!(!gone("Payments are not configured."));
    }
}

#[cfg(test)]
mod plan_from_price_tests {
    use serde_json::json;

    #[test]
    fn lookup_key_then_metadata() {
        let keyed = json!({"lookup_key": "pro_annual_eur", "metadata": {}});
        assert_eq!(super::plan_from_price(&keyed), Some(("pro", "annual")));
        // Old price after the lookup key moved to the new one.
        let old = json!({"lookup_key": null, "metadata": {"plan": "basic", "billing": "monthly"}});
        assert_eq!(super::plan_from_price(&old), Some(("basic", "monthly")));
        let unknown = json!({"lookup_key": null, "metadata": {}});
        assert_eq!(super::plan_from_price(&unknown), None);
        assert_eq!(super::plan_from_price(&json!(null)), None);
    }
}
