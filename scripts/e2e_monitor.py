#!/usr/bin/env python3
"""
metatron KVM2 end-to-end monitor
Daily health check covering all test accounts and platform features.
New feature checks are added here as features ship — one script, one report.

Checks (reviewed with Nick 2026-12-08; dropped then: 3, 4, 6, 8b, 19 and the
"N/A on production" rows). Production never has kevin.metatron.testing+*
accounts, so account-based checks run on dev only ("a"); "b" checks run on
production; shared checks run once.

  1a. All 7 dev test accounts log in.
  1b. Production /auth/login is up and rejects a wrong password.
  2a. Founder deck opens (shown = 200, hidden = 403) + IPFS profile snapshot.
  5a. Investor profile loads.
  8.  A weekly-matches email reached the test inbox in the last 8 days (IMAP).
  9a/10a. Kevin replies to the Pro test account through the WhatsApp/Telegram
      code path (/kevin/test-reply, cron secret, test accounts only); 9a first
      clears that account's Kevin history so each run is a fresh chat.
  11a/11b. kevin-learning cron endpoint up and enforcing its secret.
  12a/12b. Users per plan + Kevin model usage (7 days), information only.
  13a/13b. Telegram bots running, few errors.
  14a/14b. Email bounces (7 days).
  15a. Each test account's plan matches its name.
  16a. Call Intelligence: Free/Basic 403, Pro 200.
  17a/17b. Payments switch + Stripe webhook rejects a forged signature (this
      is the daily "stripe webhook: bad signature" WARN in the backend logs).
  18a. Stripe sandbox subscriptions match the database.
  20. Every AI model Kevin uses exists and has credit.
  21. KVM2 security updates.
  22a/22b. WhatsApp: webhook verification, Meta access token, errors in 24h.
  23a/23b. Inbound email endpoint (kevin@/hello@ via the Cloudflare Worker)
      rejects requests without the secret.
  24. PowerPoint converter (Gotenberg) healthy.
  25. ElevenLabs voice: each key + voice makes a 2-character test clip.
  26. KVM2 disk space + SSL certificates for every metatron.id host.

Not covered here: the proactive high-value-match notification (fires once
per match the first time it crosses the score threshold, so it isn't a good
fit for a repeatable daily check against already-scored test-account
matches — verify that one manually if it's ever suspect).

Setup on KVM2:
  1. Copy to /root/e2e_monitor.py
  2. Crontab runs it daily at 18:00 Europe/Vienna (16+17 UTC with a TZ guard), sourcing /root/.env
  3. Ensure /root/.env exports: GMAIL_APP_PASSWORD, CRON_SECRET
     (PINATA_GATEWAY, BACKEND_URL, PLATFORM_URL have sensible defaults)

Required env vars:
  GMAIL_APP_PASSWORD  — Gmail app password for kevin.metatron.testing@gmail.com
  CRON_SECRET         — Bearer token for /api/cron/* endpoints (from Vercel env)
  PINATA_GATEWAY      — Pinata gateway hostname (default: gateway.pinata.cloud)
  BACKEND_URL         — Backend API base URL, production (default: http://localhost:4000)
  FRONTEND_URL        — Vercel frontend URL for cron endpoints (default: https://kevin.metatron.id)

Dev-environment checks don't use TEST_PASSWORD or CRON_SECRET from the
shell-sourced env at all -- dev has its own database with its own
credentials, so those checks read them straight out of /root/.env.dev
(DEV_ENV_FILE) rather than requiring the crontab to source a second env
file. DEV_BACKEND_URL defaults to http://localhost:4001.
"""

import json
import os
import re
import imaplib
import email as email_lib
from email.header import decode_header, make_header
import requests
import smtplib
import subprocess
import datetime
from email.mime.text import MIMEText
from email.mime.multipart import MIMEMultipart
from email.utils import parsedate_to_datetime

# ── CONFIG ────────────────────────────────────────────────────────────────────
PINATA_GATEWAY     = os.environ.get("PINATA_GATEWAY", "gateway.pinata.cloud")
BACKEND_URL        = os.environ.get("BACKEND_URL", "http://localhost:4000")
CRON_SECRET        = os.environ["CRON_SECRET"]
# No production equivalent of TEST_PASSWORD/DEV_ACCOUNTS on purpose as of
# 2026-09-23: production must never have the kevin.metatron.testing+* dev
# test accounts on it (a stray one from 2026-07-29 was found and removed).
# See render_production_auth_health_check / render_na_check below for what
# production actually gets checked instead.
GMAIL_USER         = "kevin.metatron.testing@gmail.com"
GMAIL_APP_PASSWORD = os.environ["GMAIL_APP_PASSWORD"]
REPORT_TO          = "nick@metatron.id"
SECURITY_SEEN_FILE = "/root/.e2e_security_seen.json"  # check 21: first day each pending update was seen
SECURITY_GRACE_DAYS = 2

# Dev environment (separate database + backend, port 4001) — the tier-gating
# fixes and Investor Pro tier from the 2026-07-28 subscription-engine audit
# only exist here, not on production yet, so these checks run against dev
# specifically rather than BACKEND_URL above.
DEV_BACKEND_URL = os.environ.get("DEV_BACKEND_URL", "http://localhost:4001")
DEV_ENV_FILE    = os.environ.get("DEV_ENV_FILE", "/root/.env.dev")

# Role/tier ladder — name -> expected (is_basic, is_pro). Free is (False, False).
DEV_ACCOUNTS = {
    "founder":      ("kevin.metatron.testing+founder@gmail.com",      (False, False)),
    "founderbasic": ("kevin.metatron.testing+founderbasic@gmail.com", (True, False)),
    "founderpro":   ("kevin.metatron.testing+founderpro@gmail.com",   (False, True)),
    "investor":     ("kevin.metatron.testing+investor@gmail.com",     (False, False)),
    "investorbasic":("kevin.metatron.testing+investorbasic@gmail.com",(True, False)),
    "investorpro":  ("kevin.metatron.testing+investorpro@gmail.com",  (False, True)),
    "connector":    ("kevin.metatron.testing+connector@gmail.com",    (False, False)),
}
# ─────────────────────────────────────────────────────────────────────────────


def read_env_file_value(path, key):
    """Reads one KEY=value line out of a raw .env-style file without sourcing
    the whole thing into the process environment. Used only for DEV_TEST_PASSWORD
    (dev's TEST_PASSWORD differs from production's, since dev has its own
    database) -- everything else this script needs still comes from the normal
    crontab-sourced environment."""
    try:
        with open(path) as f:
            for line in f:
                line = line.strip()
                if line.startswith(f"{key}="):
                    value = line.split("=", 1)[1].strip()
                    # Mirror shell `source` behavior: strip one layer of
                    # matching quotes, since bash does this automatically
                    # but a naive split doesn't.
                    if len(value) >= 2 and value[0] == value[-1] and value[0] in "\"'":
                        value = value[1:-1]
                    return value
    except OSError:
        pass
    return None


DEV_TEST_PASSWORD = read_env_file_value(DEV_ENV_FILE, "TEST_PASSWORD")
DEV_CRON_SECRET   = read_env_file_value(DEV_ENV_FILE, "CRON_SECRET")
# Test-mode key only; check 18a refuses anything else.
DEV_STRIPE_SECRET_KEY = read_env_file_value(DEV_ENV_FILE, "STRIPE_SECRET_KEY")

# Paid ladder accounts are real Stripe test-mode subscriptions since
# 2026-10-23 (not tiers set by hand in the database), so check 18a can compare
# Stripe's record with ours. Free accounts must have no active subscription.
STRIPE_LADDER = {
    "founder":       None,
    "founderbasic":  "basic",
    "founderpro":    "pro",
    "investor":      None,
    "investorbasic": "basic",
    "investorpro":   "pro",
}

NGINX_ACCESS_LOGS = ["/var/log/nginx/access.log", "/var/log/nginx/access.log.1"]


def pinata_url(cid):
    gateway = PINATA_GATEWAY.rstrip("/")
    if not gateway.startswith("http"):
        gateway = f"https://{gateway}"
    return f"{gateway}/ipfs/{cid}"


def get_dev_jwt(email):
    return get_jwt(email, base_url=DEV_BACKEND_URL, password=DEV_TEST_PASSWORD)


def get_jwt(email, password, base_url=None):
    r = requests.post(
        f"{base_url or BACKEND_URL}/auth/login",
        json={"email": email, "password": password},
        timeout=10,
    )
    r.raise_for_status()
    d = r.json()
    # A test account with 2FA switched on gets a partial token instead of a
    # session -- say so plainly rather than failing on a bare KeyError('token')
    # (founderbasic, 2026-10-22).
    if d.get("requires_2fa"):
        raise RuntimeError("2FA is enabled on this test account, so password-only login can't finish")
    if "token" not in d:
        raise RuntimeError(f"login returned no token (keys: {sorted(d)})")
    return d["token"]


def check_pinata(cid):
    try:
        r = requests.get(pinata_url(cid), timeout=15)
        return r.status_code, len(r.content)
    except Exception as e:
        return None, str(e)


def check_profile(jwt, base_url=None):
    r = requests.get(
        f"{base_url or BACKEND_URL}/profile",
        headers={"Authorization": f"Bearer {jwt}"},
        timeout=10,
    )
    r.raise_for_status()
    return r.json()


def check_subscription(jwt, base_url=None):
    r = requests.get(
        f"{base_url or BACKEND_URL}/subscriptions/status",
        headers={"Authorization": f"Bearer {jwt}"},
        timeout=10,
    )
    r.raise_for_status()
    return r.json()


def check_kevin_chat(email, message, cron_secret, timeout=60, base_url=None):
    """
    Sends one message through /kevin/test-reply, which runs exactly the code
    WhatsApp and Telegram use (kevin_reply_for_linked_user). Changed
    2026-12-08: this used /kevin/chat, the old web chat no user reaches.
    Doesn't show which model answered; check 20 tests each provider.
    """
    r = requests.post(
        f"{base_url or BACKEND_URL}/kevin/test-reply",
        json={"email": email, "message": message},
        headers={"x-cron-secret": cron_secret or ""},
        timeout=timeout,
    )
    r.raise_for_status()
    return r.json().get("reply", "")


def check_kevin_learning_endpoint_secured(base_url=None):
    """
    Confirms /cron/kevin-learning is alive and still enforces its secret,
    without actually triggering a real (costly) synthesis run — that's
    already scheduled weekly via its own crontab entry.
    """
    unauth = requests.post(f"{base_url or BACKEND_URL}/cron/kevin-learning", timeout=10)
    return unauth.status_code


TELEGRAM_BOT_ERROR_WINDOW_HOURS = 24
TELEGRAM_BOT_ERROR_THRESHOLD = 10


def check_telegram_bot_health(service_name="kevin-bot.service"):
    """
    Runs locally on KVM2 (this script is cron'd there directly), so it can
    check systemd + journald state without any network call. Deliberately
    does NOT call Telegram's getUpdates itself -- that would steal the live
    long-poll connection from the bot service and cause a 409 Conflict,
    which is exactly the kind of self-inflicted noise a health check should
    avoid, not create. service_name is kevin-bot.service (production, the
    real bot) or kevin-bot-dev.service (dev, its own separate bot + token).
    """
    active = subprocess.run(
        ["systemctl", "is-active", service_name],
        capture_output=True, text=True, timeout=10,
    ).stdout.strip()

    log_out = subprocess.run(
        ["journalctl", "-u", service_name, "--since", f"-{TELEGRAM_BOT_ERROR_WINDOW_HOURS}h", "--no-pager", "-o", "cat"],
        capture_output=True, text=True, timeout=15,
    ).stdout
    log_lines = log_out.splitlines()
    error_lines = [l for l in log_lines if "[ERROR]" in l]
    return active, len(log_lines), error_lines


def fetch_usage_report(base_url=None, cron_secret=None):
    """Subscriber counts per role+tier, Kevin chat model usage per tier, and
    platform-wide LLM spend by model/feature (last 7 days)."""
    r = requests.get(
        f"{base_url or BACKEND_URL}/cron/usage-report",
        headers={"x-cron-secret": cron_secret or CRON_SECRET},
        timeout=15,
    )
    r.raise_for_status()
    return r.json()


# Usage reports per environment tag, kept for the spend section of the email.
SPEND_REPORTS = {}


def render_usage_report_check(lines, drifts, number, tag, base_url, cron_secret):
    """Shared body for Check 11 -- called once per environment so dev and
    production always show their own real (or genuinely zero) numbers side
    by side, instead of only ever reflecting whichever single BACKEND_URL
    happened to be configured."""
    lines.append(f"## Check {number} — Subscribers per tier + model usage (last 7 days) [{tag}]")
    try:
        report = fetch_usage_report(base_url=base_url, cron_secret=cron_secret)
        SPEND_REPORTS[tag] = report

        lines.append("Subscribers by role/tier:")
        by_role = {}
        for row in report.get("subscriber_counts", []):
            by_role.setdefault(row["role"], []).append((row["tier"], row["count"]))
        if not by_role:
            lines.append("- (no users yet)")
        for role, tiers in sorted(by_role.items()):
            total = sum(c for _, c in tiers)
            tier_str = ", ".join(f"{t}={c}" for t, c in sorted(tiers))
            lines.append(f"- {role} ({total} total): {tier_str}")

        lines.append("")
        lines.append("Kevin chat model usage by tier:")
        by_tier = {}
        for row in report.get("model_usage", []):
            by_tier.setdefault(row["tier"], []).append((row["provider"], row["model"], row["count"]))
        if not by_tier:
            lines.append("- (no Kevin chat activity in the last 7 days)")
        for tier, rows in sorted(by_tier.items()):
            tier_total = sum(c for _, _, c in rows)
            lines.append(f"- {tier} ({tier_total} replies):")
            for provider, model, count in rows:
                pct = (count / tier_total * 100) if tier_total else 0
                lines.append(f"    {provider}/{model}: {count} ({pct:.0f}%)")

        lines.append("")
        lines.append("Platform-wide LLM spend by model (last 7 days):")
        spend_by_model = report.get("spend_by_model", [])
        model_total = sum(row["cost_usd"] for row in spend_by_model)
        if not spend_by_model:
            lines.append("- (no tracked spend in the last 7 days)")
        for row in spend_by_model:
            lines.append(f"- {row['provider']}/{row['model']}: ${row['cost_usd']:.4f}")
        lines.append(f"- TOTAL: ${model_total:.4f}")

        lines.append("")
        lines.append("Platform-wide LLM spend by feature (last 7 days):")
        spend_by_feature = report.get("spend_by_feature", [])
        if not spend_by_feature:
            lines.append("- (no tracked spend in the last 7 days)")
        for row in spend_by_feature:
            lines.append(f"- {row['feature']}: ${row['cost_usd']:.4f}")
    except Exception as e:
        lines.append(f"- ⚠ DRIFT — usage report request failed: {e}")
        drifts.append(f"usage report ({tag}) failed: {e}")
    lines.append("")


def fetch_bounce_report(days=7, base_url=None, cron_secret=None):
    """Bounce counts per email type + bounce classification (Permanent/Transient),
    and how many of each were auto-retried as plaintext. Covers only email types
    sent via the backend's send_tracked_email helper (currently: high_value_match)
    — the weekly/monthly digest emails are sent directly from Next.js cron routes
    on a separate code path not yet wired into this tracking."""
    r = requests.get(
        f"{base_url or BACKEND_URL}/api/founders/bounce-report",
        headers={"x-cron-secret": cron_secret or CRON_SECRET},
        params={"days": days},
        timeout=15,
    )
    r.raise_for_status()
    return r.json()


def render_bounce_report_check(lines, drifts, number, tag, base_url, cron_secret):
    """Shared body for Check 13, called once per environment for the same
    reason as render_usage_report_check above."""
    lines.append(f"## Check {number} — Email bounces + plaintext retries (last 7 days) [{tag}]")
    try:
        bounce_rows = fetch_bounce_report(days=7, base_url=base_url, cron_secret=cron_secret)
        if not bounce_rows:
            lines.append("- no bounces in the last 7 days")
        else:
            for row in bounce_rows:
                btype = row.get("bounce_type") or "unknown"
                count = row.get("count", 0)
                resent = row.get("plaintext_resent_count", 0)
                lines.append(
                    f"- {row.get('email_type', '—')} / {btype}: {count} bounced, {resent} auto-retried as plaintext"
                )
                if btype.lower() == "transient" and resent < count:
                    lines.append(f"    ⚠ {count - resent} transient bounce(s) not yet retried")
    except Exception as e:
        lines.append(f"- ⚠ DRIFT — bounce report fetch failed: {e}")
        drifts.append(f"bounce report ({tag}) fetch failed: {e}")
    lines.append("")


def check_investor_profile(jwt, base_url=None):
    r = requests.get(
        f"{base_url or BACKEND_URL}/investor-profile",
        headers={"Authorization": f"Bearer {jwt}"},
        timeout=10,
    )
    r.raise_for_status()
    return r.json()


def imap_fetch(hours):
    """Returns list of {from, to, subject, date} for all mail (all folders) in
    last N hours. A single flaky/malformed message's FETCH must never abort
    the whole scan -- a busy day can have 80+ messages to fetch one at a
    time, and Gmail occasionally errors on one of them (seen 2026-09-22:
    "command: FETCH => System Error" took out checks 6, 7, 8, and 8b all at
    once from a single bad fetch). Skip just that message and keep going."""
    mail = imaplib.IMAP4_SSL("imap.gmail.com")
    try:
        mail.login(GMAIL_USER, GMAIL_APP_PASSWORD)
        mail.select('"[Gmail]/All Mail"')
        cutoff_dt = datetime.datetime.now(datetime.timezone.utc) - datetime.timedelta(hours=hours)
        since_str = cutoff_dt.strftime("%d-%b-%Y")
        _, data = mail.search(None, f'(SINCE "{since_str}")')
        msgs = []
        skipped = 0
        for num in (data[0].split() if data[0] else []):
            try:
                _, msg_data = mail.fetch(num, "(RFC822)")
            except Exception:
                skipped += 1
                continue
            if not msg_data or not msg_data[0]:
                continue
            msg = email_lib.message_from_bytes(msg_data[0][1])
            date_str = msg.get("Date", "")
            try:
                dt = parsedate_to_datetime(date_str).astimezone(datetime.timezone.utc)
                if dt < cutoff_dt:
                    continue
            except Exception:
                pass
            raw_subj = msg.get("Subject", "")
            try:
                decoded_subj = str(make_header(decode_header(raw_subj)))
            except Exception:
                decoded_subj = raw_subj
            msgs.append({
                "from": msg.get("From", ""),
                "to": msg.get("To", ""),
                "subject": decoded_subj,
                "date": date_str,
            })
        if skipped:
            print(f"imap_fetch: skipped {skipped} message(s) that failed to FETCH")
        return msgs
    finally:
        try:
            mail.logout()
        except Exception:
            pass



def check_tier_assignments(base_url, password, accounts=DEV_ACCOUNTS):
    """
    Logs into every test account and compares its actual (is_basic,
    is_pro) against what its name promises. Would have caught this session's
    "founder silently drifted to Basic" and "founderpro degraded to Free"
    incidents on day one instead of being found by hand weeks later.
    Returns a list of (name, expected, actual) mismatches -- empty if clean.
    """
    mismatches = []
    for name, (email, expected) in accounts.items():
        jwt = get_jwt(email, base_url=base_url, password=password)
        r = requests.get(
            f"{base_url}/auth/me",
            headers={"Authorization": f"Bearer {jwt}"},
            timeout=10,
        )
        r.raise_for_status()
        d = r.json()
        actual = (d.get("is_basic"), d.get("is_pro"))
        if actual != expected:
            mismatches.append((name, expected, actual))
    return mismatches


def check_call_intelligence_gating(base_url, password, accounts=DEV_ACCOUNTS):
    """
    Free and Basic must get 403 from Call Intelligence, Pro must get 200 --
    this is the exact bug fixed in the 2026-07-28 audit (a legacy investor
    bypass could let free-tier investors through). Checks one Free, one
    Basic + one Pro account per role. Returns a list of failure strings, empty if clean.
    """
    cases = [
        ("founder", 403), ("founderbasic", 403), ("founderpro", 200),
        ("investor", 403), ("investorbasic", 403), ("investorpro", 200),
    ]
    failures = []
    for name, expected_status in cases:
        email, _ = accounts[name]
        jwt = get_jwt(email, base_url=base_url, password=password)
        r = requests.get(
            f"{base_url}/calls",
            headers={"Authorization": f"Bearer {jwt}"},
            timeout=10,
        )
        if r.status_code != expected_status:
            failures.append(f"{name}: expected {expected_status}, got {r.status_code}")
    return failures


def render_login_check(lines, drifts, number, tag, base_url, password, accounts):
    """Check 1a (dev only -- see render_production_auth_health_check for 1b).
    Returns a jwts dict (fewer entries than `accounts` if some logins fail)."""
    lines.append(f"## Check {number} — Account logins [{tag}]")
    jwts = {}
    if not password:
        lines.append(f"- ⚠ DRIFT — no password available for {tag}")
        drifts.append(f"account logins ({tag}): no password available")
        lines.append("")
        return jwts
    for key, (email, _expected_tier) in accounts.items():
        try:
            jwts[key] = get_jwt(email, base_url=base_url, password=password)
            lines.append(f"- {key} ({email}): ✓ login OK")
        except Exception as e:
            lines.append(f"- {key} ({email}): ⚠ DRIFT — login failed: {e}")
            drifts.append(f"{key} login failed ({tag}): {e}")
    lines.append("")
    return jwts


def render_production_auth_health_check(lines, drifts, number, tag, base_url):
    """Check 1b. Production must never have the `kevin.metatron.testing+*`
    dev test accounts on it (found and removed a stray one 2026-09-23) --
    so unlike 1a, this doesn't attempt any login. It instead confirms the
    auth endpoint itself is alive and correctly rejects bad credentials,
    which is the only thing genuinely testable here without real users.
    Every check that depends on a *specific* test account's tier/role
    behavior (2b-5b, 9b, 10b, 15b, 16b) has nothing to attach to on
    production and is rendered as an explicit N/A via render_na_check
    instead of attempting -- and always failing -- a fake login."""
    lines.append(f"## Check {number} — Auth endpoint health (no test accounts on production by design) [{tag}]")
    try:
        r = requests.post(
            f"{base_url}/auth/login",
            json={"email": "e2e-monitor-nonexistent@example.com", "password": "wrong"},
            timeout=10,
        )
        if r.status_code == 401:
            lines.append("- /auth/login correctly rejects invalid credentials (401): ✓")
        else:
            lines.append(f"- ⚠ DRIFT — expected 401 for invalid credentials, got {r.status_code}")
            drifts.append(f"production auth endpoint returned {r.status_code} for invalid credentials, expected 401")
    except Exception as e:
        lines.append(f"- ⚠ DRIFT — auth endpoint unreachable: {e}")
        drifts.append(f"production auth endpoint unreachable ({tag}): {e}")
    lines.append("")


def render_na_check(lines, number, tag, title):
    """Used for the production half of any check that fundamentally
    requires a specific logged-in test account (tier/role behavior,
    Kevin chat by tier, gating) -- which must never exist on production.
    Deliberately does NOT touch `drifts`: "no test accounts on production"
    is the correct, desired state now, not a problem to signal daily."""
    lines.append(f"## Check {number} — {title} [{tag}]")
    lines.append("- N/A — no test accounts exist on production by design; verified on dev only (see the matching \"a\" check)")
    lines.append("")


def render_free_founder_check(lines, drifts, today, number, tag, base_url, jwts):
    """Check 2a: the free founder's deck opens (shown = 200, hidden = 403)
    and their IPFS profile snapshot is reachable."""
    lines.append(f"## Check {number} — Founder deck + profile [{tag}]")
    founder_profile = {}
    days_since = 0
    if "founder" in jwts:
        try:
            founder_profile = check_profile(jwts["founder"], base_url=base_url)
            deck_url = founder_profile.get("pitch_deck_url", "—")
            lines.append(f"- pitch_deck_url: {deck_url}")
            if deck_url and deck_url != "—":
                # Decks are stored as {site}/deck/<token>. Since 2026-12-06 the
                # token is a private file (32 hex) served by the backend; older
                # decks are IPFS CIDs (or gateway /ipfs/<cid>).
                cid = deck_url.split("/deck/")[-1].split("/ipfs/")[-1].split("?")[0]
                if re.fullmatch(r"[0-9a-f]{32}", cid):
                    try:
                        r = requests.get(f"{base_url or BACKEND_URL}/uploads/file/{cid}", timeout=30)
                        s1, sz1 = r.status_code, len(r.content)
                    except Exception as e:
                        s1, sz1 = None, str(e)
                    public = founder_profile.get("deck_public", True)
                    want = 200 if public else 403
                    if s1 == want:
                        lines.append(f"- private deck: HTTP {s1} ({'shown' if public else 'hidden'}), {sz1}B ✓")
                    else:
                        lines.append(f"- private deck: ⚠ DRIFT — HTTP {s1}, expected {want}: {sz1}")
                        drifts.append(f"private deck unreachable ({tag}): {s1}")
                else:
                    s1, sz1 = check_pinata(cid)
                    if s1 == 200:
                        lines.append(f"- deck CID: HTTP {s1}, {sz1}B ✓")
                    else:
                        lines.append(f"- deck CID: ⚠ DRIFT — HTTP {s1}: {sz1}")
                        drifts.append(f"deck Pinata unreachable ({tag}): {s1}")

            context_url = founder_profile.get("context_ipfs_url")
            if context_url:
                cid = context_url.split("/ipfs/")[-1]
                s2, sz2 = check_pinata(cid)
                if s2 == 200:
                    lines.append(f"- context CID: HTTP {s2}, {sz2}B ✓")
                else:
                    lines.append(f"- context CID: ⚠ DRIFT — HTTP {s2}: {sz2}")
                    drifts.append(f"context Pinata unreachable ({tag}): {s2}")
            else:
                lines.append("- context CID: ⚠ DRIFT — no context_ipfs_url in profile")
                drifts.append(f"no context_ipfs_url ({tag})")
        except Exception as e:
            lines.append(f"- ⚠ DRIFT — profile fetch failed: {e}")
            drifts.append(f"founder profile failed ({tag}): {e}")
    else:
        lines.append("- ⚠ skipped (login failed)")
    lines.append("")
    return founder_profile, days_since


def render_investor_profile_check(lines, drifts, number, tag, base_url, jwts):
    """Check 5a/5b."""
    lines.append(f"## Check {number} — Investor: profile [{tag}]")
    if "investor" in jwts:
        try:
            ip = check_investor_profile(jwts["investor"], base_url=base_url)
            sectors = ip.get("sectors", "—")
            stages  = ip.get("stages", "—")
            lines.append(f"- sectors: {sectors}")
            lines.append(f"- stages: {stages}")
            if not sectors and not stages:
                drifts.append(f"investor profile empty ({tag}) — no sectors or stages")
        except Exception as e:
            lines.append(f"- ⚠ profile check failed: {e}")
            drifts.append(f"investor profile failed ({tag}): {e}")
    else:
        lines.append("- ⚠ skipped (login failed)")
    lines.append("")


KEVIN_RESET_TABLES = ("kevin_memories", "kevin_text_memories", "kevin_chat_turns", "kevin_chat_context")


def reset_dev_kevin_history(lines, email):
    """
    Clears the dev founderpro test account's Kevin memory and chat history
    before checks 9a/10a, so every run tests a fresh conversation. Without
    it, the same daily questions piled up and Kevin began answering "we've
    discussed this a few times" (seen 2026-12-08). Dev database only, and
    only rows of this one test account.
    """
    _reset_dev_kevin_history(lines, email)


def _reset_dev_kevin_history(lines, email):
    db_url = read_env_file_value(DEV_ENV_FILE, "BACKEND_DATABASE_URL")
    if not db_url:
        lines.append("- note: couldn't reset Kevin history (no dev BACKEND_DATABASE_URL)")
        return
    uid = "(SELECT id FROM users WHERE email = '" + email.replace("'", "''") + "')"
    sql = "; ".join(f"DELETE FROM {t} WHERE user_id = {uid}" for t in KEVIN_RESET_TABLES)
    try:
        r = subprocess.run(["psql", db_url, "-v", "ON_ERROR_STOP=1", "-qAtc", sql],
                           capture_output=True, text=True, timeout=30)
        if r.returncode == 0:
            lines.append("- Kevin history reset for a fresh conversation: ✓")
        else:
            lines.append(f"- note: Kevin history reset failed: {r.stderr.strip()[:200]}")
    except Exception as e:
        lines.append(f"- note: Kevin history reset failed: {e}")


def render_kevin_chat_check(lines, drifts, number, tag, base_url, title, message, timeout=60, reset_first=False):
    """Checks 9a/10a: Kevin answers the Pro test account through the
    WhatsApp/Telegram code path."""
    lines.append(f"## Check {number} — {title} [{tag}]")
    email = DEV_ACCOUNTS["founderpro"][0]
    if reset_first:
        reset_dev_kevin_history(lines, email)
    try:
        reply = check_kevin_chat(email, message, DEV_CRON_SECRET, timeout=timeout, base_url=base_url)
        if reply.strip():
            lines.append(f"- reply received ({len(reply)} chars): ✓")
        else:
            lines.append("- ⚠ DRIFT — empty reply")
            drifts.append(f"kevin chat ({tag}) {title}: empty reply")
    except Exception as e:
        lines.append(f"- ⚠ DRIFT — request failed: {e}")
        drifts.append(f"kevin chat ({tag}) {title} failed: {e}")
    lines.append("")


def render_kevin_learning_check(lines, drifts, number, tag, base_url):
    """Check 11a/11b."""
    lines.append(f"## Check {number} — kevin-learning cron endpoint (reachability + auth only) [{tag}]")
    try:
        status = check_kevin_learning_endpoint_secured(base_url=base_url)
        if status == 401:
            lines.append("- unauthenticated request correctly rejected (401): ✓")
        else:
            lines.append(f"- ⚠ DRIFT — expected 401 without secret, got {status}")
            drifts.append(f"kevin-learning endpoint ({tag}) returned {status} without secret, expected 401")
    except Exception as e:
        lines.append(f"- ⚠ DRIFT — request failed: {e}")
        drifts.append(f"kevin-learning endpoint check ({tag}) failed: {e}")
    lines.append("")


def render_telegram_bot_check(lines, drifts, number, tag, service_name):
    """Check 13a/13b."""
    lines.append(f"## Check {number} — Telegram bot ({service_name}) health [{tag}]")
    try:
        active, log_line_count, error_lines = check_telegram_bot_health(service_name)
        if active != "active":
            lines.append(f"- ⚠ DRIFT — {service_name} is not active (status: {active})")
            drifts.append(f"{service_name} not active: {active}")
        else:
            lines.append(f"- {service_name}: ✓ active")
        lines.append(
            f"- log lines in last {TELEGRAM_BOT_ERROR_WINDOW_HOURS}h: {log_line_count}, "
            f"errors: {len(error_lines)}"
        )
        if len(error_lines) > TELEGRAM_BOT_ERROR_THRESHOLD:
            lines.append(
                f"- ⚠ DRIFT — {len(error_lines)} errors logged in last "
                f"{TELEGRAM_BOT_ERROR_WINDOW_HOURS}h (threshold {TELEGRAM_BOT_ERROR_THRESHOLD})"
            )
            drifts.append(f"{service_name} logged {len(error_lines)} errors in last {TELEGRAM_BOT_ERROR_WINDOW_HOURS}h")
            for e in error_lines[-3:]:
                lines.append(f"    {e}")
    except Exception as e:
        lines.append(f"- ⚠ DRIFT — telegram bot health check failed: {e}")
        drifts.append(f"telegram bot health check ({tag}) failed: {e}")
    lines.append("")


def render_tier_assignment_check(lines, drifts, number, tag, base_url, password):
    """Check 15a/15b."""
    lines.append(f"## Check {number} — Tier assignments (founder/investor free-basic-pro ladder) [{tag}]")
    if not password:
        lines.append(f"- ⚠ DRIFT — no password available for {tag}")
        drifts.append(f"tier assignment check ({tag}): no password available")
        lines.append("")
        return
    try:
        mismatches = check_tier_assignments(base_url, password)
        if not mismatches:
            lines.append(f"- all {len(DEV_ACCOUNTS)} accounts correctly tiered: ✓")
        else:
            for name, expected, actual in mismatches:
                lines.append(
                    f"- ⚠ DRIFT — {name}: expected (is_basic={expected[0]}, is_pro={expected[1]}), "
                    f"got (is_basic={actual[0]}, is_pro={actual[1]})"
                )
                drifts.append(f"tier mismatch ({tag}): {name} expected {expected}, got {actual}")
    except Exception as e:
        lines.append(f"- ⚠ DRIFT — tier assignment check failed: {e}")
        drifts.append(f"tier assignment check ({tag}) failed: {e}")
    lines.append("")


def render_call_intelligence_gating_check(lines, drifts, number, tag, base_url, password):
    """Check 16a/16b."""
    lines.append(f"## Check {number} — Call Intelligence gating (free/basic=403, pro=200) [{tag}]")
    if not password:
        lines.append(f"- ⚠ DRIFT — no password available for {tag}")
        drifts.append(f"call intelligence gating check ({tag}): no password available")
        lines.append("")
        return
    try:
        failures = check_call_intelligence_gating(base_url, password)
        if not failures:
            lines.append("- free correctly denied, basic/pro correctly allowed: ✓")
        else:
            for f in failures:
                lines.append(f"- ⚠ DRIFT — {f}")
                drifts.append(f"call intelligence gating ({tag}): {f}")
    except Exception as e:
        lines.append(f"- ⚠ DRIFT — call intelligence gating check failed: {e}")
        drifts.append(f"call intelligence gating check ({tag}) failed: {e}")
    lines.append("")


def render_stripe_endpoint_check(lines, drifts, number, tag, base_url, payments_required):
    """Check 17a/17b: payments switch + Stripe webhook endpoint. A request with
    a bad signature must be rejected with 400 -- that proves the route is
    mounted and STRIPE_WEBHOOK_SECRET is set, without touching any account.
    503 means the secret isn't set. Production may legitimately have payments
    off until the Stripe account is live; dev must have them on."""
    lines.append(f"## Check {number} — Stripe billing: payments switch + webhook endpoint [{tag}]")
    try:
        r = requests.get(f"{base_url}/commerce/config", timeout=10)
        r.raise_for_status()
        enabled = bool(r.json().get("payments_enabled"))
        if enabled:
            lines.append("- payments_enabled: ✓ on")
        elif payments_required:
            lines.append("- ⚠ DRIFT — payments_enabled is off")
            drifts.append(f"payments disabled ({tag})")
        else:
            lines.append("- payments_enabled: off (expected until Stripe goes live here)")

        w = requests.post(
            f"{base_url}/commerce/stripe/webhook",
            data=b"{}",
            headers={"Stripe-Signature": "t=0,v1=00", "Content-Type": "application/json"},
            timeout=10,
        )
        if w.status_code == 400:
            lines.append("- webhook rejects a bad signature (400): ✓")
        elif w.status_code == 503 and not enabled and not payments_required:
            lines.append("- webhook: STRIPE_WEBHOOK_SECRET not set (503) — fine while payments are off")
        else:
            lines.append(f"- ⚠ DRIFT — webhook returned {w.status_code}, expected 400")
            drifts.append(f"Stripe webhook ({tag}) returned {w.status_code}")
    except Exception as e:
        lines.append(f"- ⚠ DRIFT — Stripe endpoint check failed: {e}")
        drifts.append(f"Stripe endpoint check ({tag}) failed: {e}")
    lines.append("")


def stripe_active_plans(email):
    """Plans ('basic'/'pro') of every active Stripe test-mode subscription for
    customers with this email."""
    s = requests.Session()
    s.auth = (DEV_STRIPE_SECRET_KEY, "")
    customers = s.get("https://api.stripe.com/v1/customers", params={"email": email, "limit": 10}, timeout=20)
    customers.raise_for_status()
    plans = []
    for c in customers.json().get("data", []):
        subs = s.get(
            "https://api.stripe.com/v1/subscriptions",
            params={"customer": c["id"], "status": "active", "limit": 10},
            timeout=20,
        )
        subs.raise_for_status()
        for sub in subs.json().get("data", []):
            price = sub["items"]["data"][0]["price"]
            # Old prices lose their lookup key when prices change; the plan
            # metadata on every price still names it.
            key = price.get("lookup_key") or ""
            plans.append(key.split("_")[0] if key else (price.get("metadata") or {}).get("plan", ""))
    return plans


def render_stripe_sync_check(lines, drifts, number, tag, base_url, jwts):
    """Check 18a: Stripe's record of each ladder account matches ours. Paid
    accounts need exactly one active Stripe subscription on the right plan and
    an active, future-dated plan in /subscriptions/status (written by the
    webhook); free accounts need none. Catches missed webhooks and stray test
    checkouts (founder was silently Pro via Stripe, 2026-10-21)."""
    lines.append(f"## Check {number} — Stripe subscriptions match the database [{tag}]")
    if not (DEV_STRIPE_SECRET_KEY or "").startswith("sk_test_"):
        lines.append("- ⚠ DRIFT — no Stripe test-mode key in the dev env file")
        drifts.append(f"Stripe sync check ({tag}): no test-mode key")
        lines.append("")
        return
    now = datetime.datetime.now(datetime.timezone.utc)
    for name, want in STRIPE_LADDER.items():
        email = DEV_ACCOUNTS[name][0]
        try:
            plans = stripe_active_plans(email)
            problems = []
            if want is None and plans:
                problems.append(f"free account has active Stripe plan(s) {plans}")
            if want is not None and plans != [want]:
                problems.append(f"Stripe has {plans or 'no active subscription'}, expected ['{want}']")
            if want is not None:
                if name not in jwts:
                    problems.append("no login, can't read /subscriptions/status")
                else:
                    st = check_subscription(jwts[name], base_url=base_url)
                    end = st.get("subscription_period_end")
                    end_dt = datetime.datetime.fromisoformat(end.replace(" ", "T")) if end else None
                    if end_dt and end_dt.tzinfo is None:
                        end_dt = end_dt.replace(tzinfo=datetime.timezone.utc)
                    if st.get("subscription_tier") != want or st.get("subscription_status") != "active":
                        problems.append(
                            f"database says {st.get('subscription_tier')}/{st.get('subscription_status')}"
                        )
                    elif not end_dt or end_dt <= now:
                        problems.append(f"period end {end} is not in the future")
            if problems:
                lines.append(f"- ⚠ DRIFT — {name}: {'; '.join(problems)}")
                drifts.append(f"Stripe sync ({tag}) {name}: {'; '.join(problems)}")
            else:
                lines.append(f"- {name}: ✓ {want or 'free, no Stripe subscription'}")
        except Exception as e:
            lines.append(f"- ⚠ DRIFT — {name}: Stripe sync check failed: {e}")
            drifts.append(f"Stripe sync ({tag}) {name} failed: {e}")
    lines.append("")


AI_MODELS = {
    "gemini":     ["gemini-3.5-flash-lite", "gemini-2.5-flash-lite", "gemini-embedding-001"],
    "anthropic":  ["claude-haiku-4-5-20251001", "claude-sonnet-4-6", "claude-opus-4-5-20251101"],
    "openai":     ["gpt-4o-mini"],
}



def ai_keys(name):
    """The key from production's env (sourced by cron) and dev's env file,
    without duplicates -- each distinct key is checked once."""
    keys = []
    for label, value in (("production", os.environ.get(name)), ("dev", read_env_file_value(DEV_ENV_FILE, name))):
        if value and value not in [k for _, k in keys]:
            keys.append((label, value))
    return keys


def render_ai_providers_check(lines, drifts, number, tag):
    """Check 20: AI providers. Kevin's chat checks (9a/10a) only see that some
    reply came back, so a fallback can hide a dead provider -- found
    2026-10-26 when OpenRouter (since removed) had run dry and Hermes was gone
    for days unnoticed. For each key: every model Kevin uses still exists and
    a one-token request goes through (catches empty credits)."""
    lines.append(f"## Check {number} — AI providers: credits, keys and models [{tag}]")

    def drift(msg):
        lines.append(f"- ⚠ DRIFT — {msg}")
        drifts.append(msg)

    def short(r):
        return re.sub(r"\s+", " ", r.text)[:160]

    for label, key in ai_keys("GEMINI_API_KEY"):
        base = "https://generativelanguage.googleapis.com/v1beta/models"
        try:
            for model in AI_MODELS["gemini"]:
                r = requests.get(f"{base}/{model}", params={"key": key}, timeout=20)
                if r.status_code != 200:
                    drift(f"Gemini ({label} key): {model} → {r.status_code} {short(r)}")
            r = requests.post(
                f"{base}/gemini-2.5-flash-lite:generateContent", params={"key": key}, timeout=30,
                json={"contents": [{"parts": [{"text": "hi"}]}], "generationConfig": {"maxOutputTokens": 1}},
            )
            if r.status_code == 200:
                lines.append(f"- Gemini ({label} key): request ok, {len(AI_MODELS['gemini'])} models present ✓")
            else:
                drift(f"Gemini ({label} key) request failed → {r.status_code} {short(r)}")
        except Exception as e:
            drift(f"Gemini ({label} key) check error: {e}")

    for label, key in ai_keys("ANTHROPIC_API_KEY"):
        headers = {"x-api-key": key, "anthropic-version": "2023-06-01"}
        try:
            for model in AI_MODELS["anthropic"]:
                r = requests.get(f"https://api.anthropic.com/v1/models/{model}", headers=headers, timeout=20)
                if r.status_code != 200:
                    drift(f"Anthropic ({label} key): {model} → {r.status_code} {short(r)}")
            r = requests.post(
                "https://api.anthropic.com/v1/messages", headers=headers, timeout=30,
                json={"model": AI_MODELS["anthropic"][0], "max_tokens": 1, "messages": [{"role": "user", "content": "hi"}]},
            )
            if r.status_code == 200:
                lines.append(f"- Anthropic ({label} key): request ok, {len(AI_MODELS['anthropic'])} models present ✓")
            else:
                drift(f"Anthropic ({label} key) request failed → {r.status_code} {short(r)}")
        except Exception as e:
            drift(f"Anthropic ({label} key) check error: {e}")

    for label, key in ai_keys("OPENAI_API_KEY"):
        headers = {"Authorization": f"Bearer {key}"}
        try:
            model = AI_MODELS["openai"][0]
            r = requests.post(
                "https://api.openai.com/v1/chat/completions", headers=headers, timeout=30,
                json={"model": model, "max_tokens": 1, "messages": [{"role": "user", "content": "hi"}]},
            )
            if r.status_code == 200:
                lines.append(f"- OpenAI ({label} key): {model} request ok ✓")
            else:
                drift(f"OpenAI ({label} key): {model} request failed → {r.status_code} {short(r)}")
        except Exception as e:
            drift(f"OpenAI ({label} key) check error: {e}")

    lines.append("")


def render_security_updates_check(lines, drifts, number, tag):
    """Check 21: KVM2 security updates. Runs locally on KVM2, like Check 13.
    DRIFTs on any pending package from the -security pocket (a new kernel
    included) or a pending reboot; other updates are listed for info only.
    Added 2026-11-01 while waiting on the kernel fix for CVE-2026-98432
    (6.8.0-149) -- that kernel showing up here is the cue to upgrade + reboot."""
    lines.append(f"## Check {number} — KVM2 security updates (Ubuntu) [{tag}]")

    def drift(msg):
        lines.append(f"- ⚠ DRIFT — {msg}")
        drifts.append(msg)

    try:
        subprocess.run(["apt-get", "update", "-qq"], capture_output=True, text=True, timeout=180)
        upgradable = subprocess.run(
            ["apt", "list", "--upgradable"], capture_output=True, text=True, timeout=60,
        ).stdout.splitlines()
        upgradable = [l for l in upgradable if "[upgradable from:" in l]
        security = [l for l in upgradable if "-security" in l.split(" ")[0]]
        other = [l for l in upgradable if l not in security]
        running = subprocess.run(["uname", "-r"], capture_output=True, text=True, timeout=10).stdout.strip()
        lines.append(f"- running kernel: {running}")

        if security:
            # unattended-upgrades installs security updates every morning
            # (~06:30 UTC), so anything Ubuntu released after that run is
            # pending at 10:00 and gone the next day. Only DRIFT on updates
            # still pending SECURITY_GRACE_DAYS after this check first saw them.
            seen = {}
            try:
                with open(SECURITY_SEEN_FILE) as f:
                    seen = json.load(f)
            except (OSError, ValueError):
                pass
            today_s = datetime.date.today().isoformat()
            current = {}
            for l in security:
                key = l.split(" ")[0] + " " + l.split(" ")[1]  # name/pocket version
                current[key] = seen.get(key, today_s)
            try:
                with open(SECURITY_SEEN_FILE, "w") as f:
                    json.dump(current, f)
            except OSError:
                pass
            stale, fresh = [], []
            for key, first in current.items():
                age = (datetime.date.today() - datetime.date.fromisoformat(first)).days
                (stale if age >= SECURITY_GRACE_DAYS else fresh).append(key.split("/")[0])
            if fresh:
                lines.append(
                    f"- {len(fresh)} new security update(s), auto-install pending: {', '.join(fresh)}"
                )
            if stale:
                kernel = [n for n in stale if n.startswith("linux-")]
                if kernel:
                    drift(f"kernel security update available ({', '.join(kernel)}) — apt upgrade + reboot")
                drift(
                    f"{len(stale)} security update(s) pending {SECURITY_GRACE_DAYS}+ days "
                    f"(auto-install not working?): {', '.join(stale)}"
                )
        else:
            try:
                os.remove(SECURITY_SEEN_FILE)
            except OSError:
                pass
            lines.append("- no pending security updates ✓")
        if other:
            lines.append(f"- {len(other)} other update(s) (not security): {', '.join(l.split('/')[0] for l in other)}")

        if os.path.exists("/var/run/reboot-required"):
            pkgs = ""
            if os.path.exists("/var/run/reboot-required.pkgs"):
                with open("/var/run/reboot-required.pkgs") as f:
                    pkgs = ", ".join(sorted(set(f.read().split())))
            drift(f"reboot required to finish installed updates{f' ({pkgs})' if pkgs else ''}")
    except Exception as e:
        drift(f"security updates check error: {e}")

    lines.append("")


def send_report(subject, plain_body, html_body=None):
    if html_body:
        msg = MIMEMultipart("alternative")
        msg.attach(MIMEText(plain_body, "plain", "utf-8"))
        msg.attach(MIMEText(html_body, "html", "utf-8"))
    else:
        msg = MIMEText(plain_body, "plain", "utf-8")
    msg["Subject"] = subject
    msg["From"] = GMAIL_USER
    msg["To"] = REPORT_TO
    with smtplib.SMTP_SSL("smtp.gmail.com", 465) as s:
        s.login(GMAIL_USER, GMAIL_APP_PASSWORD)
        s.sendmail(GMAIL_USER, REPORT_TO, msg.as_string())


def journal_count(service, pattern, since="24 hours ago"):
    """Lines in a systemd unit's journal since `since` matching a regex."""
    try:
        out = subprocess.run(["journalctl", "-u", service, "--since", since, "--no-pager", "-o", "cat"],
                             capture_output=True, text=True, timeout=60).stdout
    except Exception:
        return None
    rx = re.compile(pattern)
    return sum(1 for l in out.splitlines() if rx.search(l))


def render_whatsapp_check(lines, drifts, number, tag, base_url, verify_token, access_token, phone_id, service):
    """Check 22a/22b (added 2026-12-08): WhatsApp is Kevin's main channel.
    The webhook answers Meta's verification, the access token still works
    (Meta tokens can expire or be revoked), and few send errors in 24h."""
    lines.append(f"## Check {number} — WhatsApp: webhook, access token, send errors [{tag}]")
    try:
        r = requests.get(f"{base_url}/whatsapp/webhook",
                         params={"hub.mode": "subscribe", "hub.verify_token": verify_token or "", "hub.challenge": "e2e-ok"},
                         timeout=10)
        if r.status_code == 200 and r.text.strip() == "e2e-ok":
            lines.append("- webhook verification: ✓")
        else:
            lines.append(f"- ⚠ DRIFT — webhook verification returned {r.status_code}")
            drifts.append(f"WhatsApp webhook ({tag}) {r.status_code}")
    except Exception as e:
        lines.append(f"- ⚠ DRIFT — webhook unreachable: {e}")
        drifts.append(f"WhatsApp webhook ({tag}) unreachable")
    if access_token and phone_id:
        try:
            r = requests.get(f"https://graph.facebook.com/v21.0/{phone_id}",
                             params={"fields": "display_phone_number,quality_rating"},
                             headers={"Authorization": f"Bearer {access_token}"}, timeout=15)
            if r.status_code == 200:
                d = r.json()
                lines.append(f"- access token works: ✓ ({d.get('display_phone_number', '?')}, quality {d.get('quality_rating', '?')})")
            else:
                lines.append(f"- ⚠ DRIFT — Meta API returned {r.status_code}: {r.text[:150]}")
                drifts.append(f"WhatsApp access token ({tag}) {r.status_code}")
        except Exception as e:
            lines.append(f"- ⚠ DRIFT — Meta API unreachable: {e}")
            drifts.append(f"WhatsApp Meta API ({tag}) unreachable")
    else:
        lines.append("- ⚠ DRIFT — WHATSAPP_ACCESS_TOKEN or WHATSAPP_PHONE_NUMBER_ID not set")
        drifts.append(f"WhatsApp env ({tag}) missing")
    n = journal_count(service, r"whatsapp.*(ERROR|errors=Some|failed)|ERROR.*whatsapp")
    if n is None:
        lines.append("- send errors (24h): couldn't read the log")
    elif n > 10:
        lines.append(f"- ⚠ DRIFT — {n} WhatsApp errors in the last 24h")
        drifts.append(f"WhatsApp errors ({tag}): {n} in 24h")
    else:
        lines.append(f"- WhatsApp errors in the last 24h: {n} ✓")
    lines.append("")


def render_inbound_email_check(lines, drifts, number, tag, base_url):
    """Check 23a/23b (added 2026-12-08): the endpoint the Cloudflare email
    Worker posts kevin@ and hello@ mail to is up and rejects requests
    without the shared secret (401)."""
    lines.append(f"## Check {number} — Inbound email endpoint (kevin@ / hello@) [{tag}]")
    try:
        r = requests.post(f"{base_url}/kevin/inbound-email", json={}, timeout=10)
        if r.status_code == 401:
            lines.append("- up and rejects requests without the secret (401): ✓")
        elif tag == "PRODUCTION" and r.status_code in (200, 400, 422):
            # Production before the hello@ triage release has no secret check
            # yet (it answers 200 and drops bad requests). Known; turns into a
            # 401 once that release ships, then this branch can go.
            lines.append(f"- up (HTTP {r.status_code}); no secret check until the hello@ triage release ships to production")
        else:
            lines.append(f"- ⚠ DRIFT — returned {r.status_code}, expected 401")
            drifts.append(f"inbound email ({tag}) {r.status_code}")
    except Exception as e:
        lines.append(f"- ⚠ DRIFT — unreachable: {e}")
        drifts.append(f"inbound email ({tag}) unreachable")
    lines.append("")


def render_gotenberg_check(lines, drifts, number, tag):
    """Check 24 (added 2026-12-08): the PowerPoint-to-PDF converter that
    deck uploads use (Gotenberg, pinned to 127.0.0.1:3001)."""
    lines.append(f"## Check {number} — PowerPoint converter (Gotenberg) [{tag}]")
    try:
        r = requests.get("http://127.0.0.1:3001/health", timeout=10)
        lo = (r.json().get("details", {}).get("libreoffice", {}) if r.status_code == 200 else {})
        if r.status_code == 200 and lo.get("status") == "up":
            lines.append("- running, LibreOffice up: ✓")
        else:
            lines.append(f"- ⚠ DRIFT — health returned {r.status_code}: {r.text[:150]}")
            drifts.append(f"Gotenberg health {r.status_code}")
    except Exception as e:
        lines.append(f"- ⚠ DRIFT — unreachable: {e}")
        drifts.append("Gotenberg unreachable")
    lines.append("")


def render_elevenlabs_check(lines, drifts, number, tag):
    """Check 25 (added 2026-12-08): Kevin's voice replies. Each distinct
    ElevenLabs key + voice can make a short clip."""
    lines.append(f"## Check {number} — Voice replies (ElevenLabs) [{tag}]")
    pairs = {}
    for label, env in (("production", None), ("dev", DEV_ENV_FILE), ("telegram dev bot", "/root/.env.telegram-dev")):
        key = os.environ.get("ELEVENLABS_API_KEY") if env is None else read_env_file_value(env, "ELEVENLABS_API_KEY")
        voice = os.environ.get("ELEVENLABS_VOICE_ID") if env is None else read_env_file_value(env, "ELEVENLABS_VOICE_ID")
        if key:
            pairs.setdefault((key, voice), []).append(label)
    if not pairs:
        lines.append("- ⚠ DRIFT — no ELEVENLABS_API_KEY set")
        drifts.append("ElevenLabs key missing")
    for (key, voice), labels in pairs.items():
        who = ", ".join(labels)
        if not voice:
            lines.append(f"- ⚠ DRIFT — {who}: ELEVENLABS_VOICE_ID not set")
            drifts.append(f"ElevenLabs voice id missing ({who})")
            continue
        try:
            # The key is restricted to text-to-speech (no account/voice read
            # permission), so prove it the only way it can be used: a 2-character clip.
            r = requests.post(f"https://api.elevenlabs.io/v1/text-to-speech/{voice}",
                              params={"output_format": "mp3_22050_32"},
                              headers={"xi-api-key": key, "Content-Type": "application/json"},
                              json={"text": "OK", "model_id": "eleven_turbo_v2_5"}, timeout=30)
            if r.status_code == 200 and len(r.content) > 500:
                lines.append(f"- {who}: key + voice work, test clip {len(r.content):,} bytes ✓")
            else:
                lines.append(f"- ⚠ DRIFT — {who}: text-to-speech returned {r.status_code}: {r.text[:150]}")
                drifts.append(f"ElevenLabs ({who}) {r.status_code}")
        except Exception as e:
            lines.append(f"- ⚠ DRIFT — {who}: {e}")
            drifts.append(f"ElevenLabs ({who}) unreachable")
    lines.append("")


SSL_HOSTS = ("metatron.id", "kevin.metatron.id", "api.metatron.id", "dev.metatron.id", "dev-api.metatron.id")


def render_server_basics_check(lines, drifts, number, tag):
    """Check 26 (added 2026-12-08): disk space on KVM2 and SSL certificates
    for every metatron.id host (warn 14 days before expiry)."""
    import shutil, socket, ssl
    lines.append(f"## Check {number} — Disk space + SSL certificates [{tag}]")
    total, used, _free = shutil.disk_usage("/")
    pct = round(100 * used / total)
    if pct >= 85:
        lines.append(f"- ⚠ DRIFT — disk {pct}% full ({used // 2**30} of {total // 2**30} GB)")
        drifts.append(f"disk {pct}% full")
    else:
        lines.append(f"- disk {pct}% full ({used // 2**30} of {total // 2**30} GB): ✓")
    ctx = ssl.create_default_context()
    for host in SSL_HOSTS:
        try:
            with socket.create_connection((host, 443), timeout=10) as sock:
                with ctx.wrap_socket(sock, server_hostname=host) as tls:
                    not_after = tls.getpeercert()["notAfter"]
            expires = datetime.datetime.strptime(not_after, "%b %d %H:%M:%S %Y %Z")
            days = (expires - datetime.datetime.utcnow()).days
            if days < 14:
                lines.append(f"- ⚠ DRIFT — {host}: certificate expires in {days} days")
                drifts.append(f"SSL {host} expires in {days} days")
            else:
                lines.append(f"- {host}: certificate valid for {days} days ✓")
        except Exception as e:
            lines.append(f"- ⚠ DRIFT — {host}: {e}")
            drifts.append(f"SSL {host}: {e}")
    lines.append("")


CHECK_HEADER_RE = re.compile(r"^## (Check \S+) — (.*?)\s*\[([^\]]+)\]\s*$")


def parse_report_sections(lines):
    """
    Splits the flat report `lines` (as built by main()) into dev/shared/
    production buckets, one entry per check: {number, title, tag, status,
    body} where status is "drift" if any line in that check's body starts
    with the ⚠ marker already used throughout, "ok" otherwise. Section
    membership is read directly from each check header's trailing [TAG] --
    the exact same tags a human reads in the plain-text version, so the two
    can never silently drift apart from each other.
    """
    dev, shared, production = [], [], []
    current = None
    order = 0

    def bucket_for(tag):
        if tag.startswith("DEV"):
            return dev
        if tag.startswith("PRODUCTION"):
            return production
        return shared

    for line in lines:
        m = CHECK_HEADER_RE.match(line)
        if m:
            number, title, tag = m.groups()
            current = {"number": number, "title": title, "tag": tag, "body": [], "status": "ok", "order": order}
            order += 1
            bucket_for(tag).append(current)
            continue
        if line.startswith("## Summary"):
            current = None
            continue
        if current is not None:
            if line.strip():
                current["body"].append(line)
            if "⚠" in line:
                current["status"] = "drift"

    return dev, shared, production


def _html_escape(s):
    return (
        str(s)
        .replace("&", "&amp;")
        .replace("<", "&lt;")
        .replace(">", "&gt;")
    )


def _render_check_card(check):
    ok = check["status"] == "ok"
    dot_color = "#22c55e" if ok else "#ef4444"
    body_html = "<br>".join(_html_escape(b) for b in check["body"]) or "<span style=\"color:#94a3b8;\">no output</span>"
    return f"""
    <tr>
      <td style="padding:14px 16px;border-bottom:1px solid #e5e7eb;vertical-align:top;width:22px;">
        <span style="display:inline-block;width:10px;height:10px;border-radius:50%;background:{dot_color};margin-top:4px;"></span>
      </td>
      <td style="padding:14px 16px 14px 0;border-bottom:1px solid #e5e7eb;vertical-align:top;">
        <div style="font-family:-apple-system,Segoe UI,Roboto,Helvetica,Arial,sans-serif;font-size:13.5px;font-weight:600;color:#111827;margin-bottom:4px;">
          {_html_escape(check['number'])} — {_html_escape(check['title'])}
        </div>
        <div style="font-family:ui-monospace,SFMono-Regular,Menlo,monospace;font-size:12px;line-height:1.6;color:#4b5563;">
          {body_html}
        </div>
      </td>
    </tr>"""


def _render_section(title, subtitle, accent, checks):
    if not checks:
        return ""
    passed = sum(1 for c in checks if c["status"] == "ok")
    total = len(checks)
    pill_bg = "#dcfce7" if passed == total else "#fee2e2"
    pill_fg = "#166534" if passed == total else "#991b1b"
    rows = "".join(_render_check_card(c) for c in checks)
    return f"""
  <tr><td style="padding:28px 0 10px 0;">
    <table role="presentation" width="100%" cellpadding="0" cellspacing="0" style="border-collapse:collapse;">
      <tr>
        <td style="border-left:4px solid {accent};padding:0 0 0 14px;">
          <div style="font-family:-apple-system,Segoe UI,Roboto,Helvetica,Arial,sans-serif;font-size:17px;font-weight:700;color:#111827;">
            {_html_escape(title)}
            <span style="display:inline-block;margin-left:10px;padding:3px 10px;border-radius:999px;font-size:11.5px;font-weight:700;background:{pill_bg};color:{pill_fg};vertical-align:middle;">
              {passed}/{total} passing
            </span>
          </div>
          <div style="font-family:-apple-system,Segoe UI,Roboto,Helvetica,Arial,sans-serif;font-size:12.5px;color:#6b7280;margin-top:2px;">
            {_html_escape(subtitle)}
          </div>
        </td>
      </tr>
    </table>
    <table role="presentation" width="100%" cellpadding="0" cellspacing="0" style="border-collapse:collapse;margin-top:12px;background:#ffffff;border:1px solid #e5e7eb;border-radius:10px;overflow:hidden;">
      {rows}
    </table>
  </td></tr>"""


def render_html_report(now_utc, overall_tag, dev, shared, production):
    overall_ok = overall_tag == "OK"
    badge_bg = "#16a34a" if overall_ok else "#dc2626"
    badge_text = "ALL SYSTEMS OK" if overall_ok else "DRIFT DETECTED"
    # Shared checks (one shared Gmail inbox scan) appear in both sections so
    # each shows the full 1-16 check list, not just its own environment-
    # specific subset.
    dev_and_shared = sorted(dev + shared, key=lambda c: c["order"])
    production_and_shared = sorted(production + shared, key=lambda c: c["order"])

    sections = "".join([
        _render_section(
            "Dev", "dev.metatron.id · port 4001 · its own database — where real feature testing happens",
            "#6c5ce7", dev_and_shared,
        ),
        _render_section(
            "Production", "kevin.metatron.id · port 4000 — infrastructure-only for now, no real users yet",
            "#0ea5e9", production_and_shared,
        ),
    ])

    return f"""<!DOCTYPE html>
<html>
<body style="margin:0;padding:0;background:#f3f4f6;">
  <table role="presentation" width="100%" cellpadding="0" cellspacing="0" style="background:#f3f4f6;padding:24px 0;">
    <tr><td align="center">
      <table role="presentation" width="640" cellpadding="0" cellspacing="0" style="width:640px;max-width:92vw;">
        <tr><td style="padding-bottom:18px;">
          <table role="presentation" width="100%" cellpadding="0" cellspacing="0">
            <tr>
              <td style="font-family:-apple-system,Segoe UI,Roboto,Helvetica,Arial,sans-serif;">
                <div style="font-size:20px;font-weight:800;color:#111827;">metatron e2e monitor</div>
                <div style="font-size:13px;color:#6b7280;margin-top:2px;">{now_utc.strftime('%Y-%m-%d %H:%M')} UTC</div>
              </td>
              <td align="right" style="vertical-align:top;">
                <span style="display:inline-block;padding:7px 14px;border-radius:8px;background:{badge_bg};color:#ffffff;font-family:-apple-system,Segoe UI,Roboto,Helvetica,Arial,sans-serif;font-size:12.5px;font-weight:700;letter-spacing:.03em;">
                  {badge_text}
                </span>
              </td>
            </tr>
          </table>
        </td></tr>
        {sections}
        <tr><td style="padding:26px 4px 0 4px;font-family:-apple-system,Segoe UI,Roboto,Helvetica,Arial,sans-serif;font-size:11.5px;color:#9ca3af;">
          Dev and Shared checks are grouped together above since Shared (IMAP inbox scan) checks currently reflect dev activity.
          Production stays infra-only until kevin.metatron.id has real users. Generated by e2e_monitor.py on KVM2.
        </td></tr>
      </table>
    </td></tr>
  </table>
</body>
</html>"""


MONID_API = "https://api.monid.ai/v1"
MONID_LOW_BALANCE_USD = 2.0
# Filled by render_monid_check, used by the email's data enrichment section.
MONID = {}


def monid_spend_by_feature(db_url, days=7):
    """Monid spend per feature from one environment's llm_usage table."""
    if not db_url:
        return {}
    sql = ("SELECT COALESCE(feature, '?'), SUM(cost_usd)::float8 FROM llm_usage "
           f"WHERE provider = 'monid' AND created_at > now() - interval '{int(days)} days' GROUP BY 1")
    r = subprocess.run(["psql", db_url, "-qAtF", "\t", "-c", sql], capture_output=True, text=True, timeout=30)
    out = {}
    for row in r.stdout.splitlines():
        if "\t" in row:
            f, c = row.split("\t", 1)
            out[f] = float(c or 0)
    return out


def render_monid_check(lines, drifts, number, tag):
    """Check 27: Monid (LinkedIn + startup data). One account and key for
    dev and production. Balance left, spend over the last 7 days per data
    source (Monid's own usage report), and per feature (our llm_usage)."""
    lines.append(f"## Check {number} — Data enrichment: Monid balance + spend [{tag}]")
    key = os.environ.get("MONID_API_KEY") or read_env_file_value(DEV_ENV_FILE, "MONID_API_KEY")
    if not key:
        lines.append("- ⚠ DRIFT — no MONID_API_KEY set")
        drifts.append("Monid: no API key")
        lines.append("")
        return
    h = {"Authorization": f"Bearer {key}"}
    try:
        b = requests.get(f"{MONID_API}/wallet/balance", headers=h, timeout=15)
        b.raise_for_status()
        balance = float(b.json()["balance"]["value"])
        MONID["balance"] = balance
        if balance < MONID_LOW_BALANCE_USD:
            lines.append(f"- ⚠ DRIFT — balance ${balance:.2f}, under ${MONID_LOW_BALANCE_USD:.0f}: top up at app.monid.ai/wallet")
            drifts.append(f"Monid balance low (${balance:.2f})")
        else:
            lines.append(f"- balance ${balance:.2f}: ✓")
    except Exception as e:
        lines.append(f"- ⚠ DRIFT — balance request failed: {e}")
        drifts.append(f"Monid balance request failed: {e}")
    try:
        u = requests.get(f"{MONID_API}/usage", params={"range": "7d"}, headers=h, timeout=15)
        u.raise_for_status()
        d = u.json()
        MONID["runs"] = d.get("totals", {}).get("runs", 0)
        MONID["cost"] = float(d.get("totals", {}).get("cost", 0) or 0)
        MONID["providers"] = [(p.get("providerName") or p.get("provider"), float(p.get("cost") or 0), p.get("runs", 0))
                              for p in d.get("providers", [])]
        lines.append(f"- spent last 7 days: ${MONID['cost']:.2f} ({MONID['runs']} calls)")
    except Exception as e:
        # Monid's usage report isn't in its public docs; don't alarm if it goes.
        lines.append(f"- note: usage report unavailable: {e}")
    try:
        MONID["features"] = {
            "Dev": monid_spend_by_feature(read_env_file_value(DEV_ENV_FILE, "BACKEND_DATABASE_URL")),
            "Production": monid_spend_by_feature(os.environ.get("BACKEND_DATABASE_URL")),
        }
    except Exception as e:
        lines.append(f"- note: per-feature spend unavailable: {e}")
    lines.append("")


def monid_lines():
    if not MONID:
        return ["(Monid report unavailable)"]
    out = []
    if "balance" in MONID:
        out.append(f"Balance left: ${MONID['balance']:.2f}")
    if "cost" in MONID:
        out.append(f"Spent, last 7 days: ${MONID['cost']:.2f} ({MONID['runs']} calls)")
        out += [f"- {name}: ${cost:.4f} ({runs} call{'s' if runs != 1 else ''})" for name, cost, runs in sorted(MONID["providers"], key=lambda x: -x[1]) if runs]
    for env, feats in MONID.get("features", {}).items():
        if feats:
            out.append(f"By feature, {env}: " + ", ".join(f"{f} ${c:.4f}" for f, c in sorted(feats.items(), key=lambda x: -x[1])))
    return out


def compact_spend_lines(tag):
    """LLM spend for one environment, last 7 days: by model, by feature, total."""
    report = SPEND_REPORTS.get(tag)
    if report is None:
        return ["(spend report unavailable)"]
    # Monid (data, not AI) has its own section.
    by_model = [r for r in report.get("spend_by_model", []) if r["provider"] != "monid"]
    env = "Dev" if tag == "DEV" else "Production"
    monid_feats = MONID.get("features", {}).get(env, {})
    by_feature = []
    for r in report.get("spend_by_feature", []):
        c = r["cost_usd"] - monid_feats.get(r["feature"], 0)
        if c > 0.00005:
            by_feature.append({"feature": r["feature"], "cost_usd": c})
    total = sum(r["cost_usd"] for r in by_model)
    out = [f"Total: ${total:.2f}"]
    if not by_model:
        return out
    out.append("By model:")
    out += [f"- {r['provider']}/{r['model']}: ${r['cost_usd']:.4f}" for r in by_model]
    out.append("By feature:")
    out += [f"- {r['feature']}: ${r['cost_usd']:.4f}" for r in by_feature]
    return out


def build_compact_report(now_utc, dev, shared, production):
    """Plain + HTML email: problems only (or one line if all is well), then
    LLM spend for dev and production. Passing checks are not shown."""
    checks = sorted(dev + shared + production, key=lambda c: c["order"])
    problems = [c for c in checks if c["status"] == "drift"]
    n = len(checks)
    env = lambda c: "Dev" if c["tag"].startswith("DEV") else ("Production" if c["tag"].startswith("PRODUCTION") else "Server")

    plain = [f"metatron monitor · {now_utc.strftime('%Y-%m-%d %H:%M')} UTC", ""]
    plain.append("PROBLEMS")
    if problems:
        for c in problems:
            plain.append(f"{env(c)} · {c['number']} — {c['title']}")
            plain += [f"  {b}" for b in c["body"] if "⚠" in b]
    else:
        plain.append(f"All {n} checks passed (dev {len(dev)}, production {len(production)}, server {len(shared)}).")
    spend = {"Dev": compact_spend_lines("DEV"), "Production": compact_spend_lines("PRODUCTION")}
    for name, sl in spend.items():
        plain += ["", f"LLM SPEND, LAST 7 DAYS — {name.upper()}"] + sl
    plain += ["", "DATA ENRICHMENT (MONID, DEV + PRODUCTION)"] + monid_lines()

    font = "font-family:-apple-system,Segoe UI,Roboto,Helvetica,Arial,sans-serif;"
    mono = "font-family:ui-monospace,SFMono-Regular,Menlo,monospace;font-size:12px;line-height:1.6;color:#4b5563;"
    if problems:
        rows = "".join(
            f"<div style=\"padding:10px 0;border-bottom:1px solid #e5e7eb;\">"
            f"<div style=\"{font}font-size:13.5px;font-weight:600;color:#991b1b;\">{_html_escape(env(c))} · {_html_escape(c['number'])} — {_html_escape(c['title'])}</div>"
            f"<div style=\"{mono}\">{'<br>'.join(_html_escape(b) for b in c['body'] if '⚠' in b)}</div></div>"
            for c in problems)
    else:
        rows = f"<div style=\"{font}font-size:14px;color:#166534;\">All {n} checks passed (dev {len(dev)}, production {len(production)}, server {len(shared)}).</div>"
    spend_html = "".join(
        f"<div style=\"{font}font-size:15px;font-weight:700;color:#111827;margin:22px 0 6px;\">LLM spend, last 7 days — {name}</div>"
        f"<div style=\"{mono}\">{'<br>'.join(_html_escape(x) for x in sl)}</div>"
        for name, sl in spend.items())
    spend_html += (f"<div style=\"{font}font-size:15px;font-weight:700;color:#111827;margin:22px 0 6px;\">Data enrichment (Monid, dev + production)</div>"
                   f"<div style=\"{mono}\">{'<br>'.join(_html_escape(x) for x in monid_lines())}</div>")
    badge_bg = "#dc2626" if problems else "#16a34a"
    badge = f"{len(problems)} PROBLEM{'S' if len(problems) != 1 else ''}" if problems else "ALL OK"
    html = f"""<!DOCTYPE html>
<html><body style="margin:0;padding:0;background:#f3f4f6;">
<table role="presentation" width="100%" cellpadding="0" cellspacing="0" style="background:#f3f4f6;padding:24px 0;"><tr><td align="center">
<table role="presentation" width="640" cellpadding="0" cellspacing="0" style="width:640px;max-width:92vw;background:#ffffff;border:1px solid #e5e7eb;border-radius:10px;"><tr><td style="padding:20px 22px;">
<div style="{font}font-size:20px;font-weight:800;color:#111827;">metatron monitor
<span style="display:inline-block;margin-left:10px;padding:5px 12px;border-radius:8px;background:{badge_bg};color:#ffffff;font-size:12px;font-weight:700;vertical-align:middle;">{badge}</span></div>
<div style="{font}font-size:13px;color:#6b7280;margin:2px 0 16px;">{now_utc.strftime('%Y-%m-%d %H:%M')} UTC</div>
{rows}
{spend_html}
</td></tr></table></td></tr></table></body></html>"""
    return "\n".join(plain), html, len(problems)


def main():
    today = datetime.date.today()
    now_utc = datetime.datetime.now(datetime.timezone.utc)

    lines = []
    drifts = []

    lines.append(f"# {now_utc.strftime('%Y-%m-%d %H:%M')} UTC")
    lines.append(
        "[DEV] = dev.metatron.id backend (port 4001, its own database) · "
        "[PRODUCTION] = kevin.metatron.id backend (port 4000) · "
        "[SHARED] = same check regardless of environment (IMAP inbox scan) — "
        "see the end of each check title."
    )
    lines.append("")

    # ── Checks 1-14: every check runs against both dev and production ────────
    # Production genuinely has no accounts yet (fresh pre-launch database), so
    # its half of each check will legitimately show "no account"/failed login
    # until that changes -- that's real signal, not something to hide. Checks
    # 6-8 (IMAP-based) stay a single shared check since they scan one shared
    # inbox that currently reflects dev activity; running the identical scan
    # twice would just duplicate the same output.

    jwts_dev = render_login_check(lines, drifts, "1a", "DEV", DEV_BACKEND_URL, DEV_TEST_PASSWORD, DEV_ACCOUNTS)
    render_production_auth_health_check(lines, drifts, "1b", "PRODUCTION", BACKEND_URL)

    render_free_founder_check(lines, drifts, today, "2a", "DEV", DEV_BACKEND_URL, jwts_dev)

    render_investor_profile_check(lines, drifts, "5a", "DEV", DEV_BACKEND_URL, jwts_dev)

    # ── Check 8: Weekly matches email ────────────────────────────────────────
    # Vercel blocks external calls to cron routes — verified by IMAP instead.
    # Not a Vercel cron at all anymore: fires hourly via a KVM2 root crontab
    # running scripts/fire_weekly_matches.mjs, which gates each send on
    # isLocalMonday8amWindow (per-recipient local Monday 8am), not a single
    # fixed UTC time. See Check 8b for per-country coverage of that.
    lines.append("## Check 8 — Weekly matches email (IMAP, last 8 days) [SHARED — reflects dev]")
    try:
        recent_week = imap_fetch(8 * 24)
        # Requires BOTH words -- "weekly" alone would never false-positive
        # here, but "match" alone does: the proactive single-match
        # notification ("Kevin found a strong match for you") isn't the
        # weekly digest and was silently satisfying this check on its own.
        weekly_seen = any(
            "weekly" in m.get("subject", "").lower() and "match" in m.get("subject", "").lower()
            for m in recent_week
            if "metatron.id" in m.get("from", "")
        )
        lines.append(f"- weekly-matches email received: {'✓ seen' if weekly_seen else '⚠ not seen in last 8 days'}")
        if not weekly_seen:
            drifts.append("no weekly-matches email received in last 8 days")
    except Exception as e:
        lines.append(f"- ⚠ IMAP weekly check error: {e}")
        recent_week = []
    lines.append("")

    # Checks 9a/10a (live Kevin replies on the Pro test account) removed
    # 2026-12-14: they cost Claude credit every day; check 20 covers keys/models.

    render_kevin_learning_check(lines, drifts, "11a", "DEV", DEV_BACKEND_URL)
    render_kevin_learning_check(lines, drifts, "11b", "PRODUCTION", BACKEND_URL)

    # ── Check 12: subscriber + model usage report, dev and production ───────
    # Informational, not pass/fail — only the request itself can DRIFT.
    render_usage_report_check(lines, drifts, "12a", "DEV", DEV_BACKEND_URL, DEV_CRON_SECRET)
    render_usage_report_check(lines, drifts, "12b", "PRODUCTION", BACKEND_URL, CRON_SECRET)

    render_telegram_bot_check(lines, drifts, "13a", "DEV", "kevin-bot-dev.service")
    render_telegram_bot_check(lines, drifts, "13b", "PRODUCTION", "kevin-bot.service")

    # ── Check 14: Email bounce report, dev and production ────────────────────
    render_bounce_report_check(lines, drifts, "14a", "DEV", DEV_BACKEND_URL, DEV_CRON_SECRET)
    render_bounce_report_check(lines, drifts, "14b", "PRODUCTION", BACKEND_URL, CRON_SECRET)

    render_tier_assignment_check(lines, drifts, "15a", "DEV", DEV_BACKEND_URL, DEV_TEST_PASSWORD)

    render_call_intelligence_gating_check(lines, drifts, "16a", "DEV", DEV_BACKEND_URL, DEV_TEST_PASSWORD)

    # ── Checks 17-19: Stripe billing (the only payment provider since 2026-10-22)
    render_stripe_endpoint_check(lines, drifts, "17a", "DEV", DEV_BACKEND_URL, payments_required=True)
    render_stripe_endpoint_check(lines, drifts, "17b", "PRODUCTION", BACKEND_URL, payments_required=False)

    render_stripe_sync_check(lines, drifts, "18a", "DEV", DEV_BACKEND_URL, jwts_dev)

    render_ai_providers_check(lines, drifts, "20", "SHARED — both environments")

    render_security_updates_check(lines, drifts, "21", "SHARED — both environments")

    render_whatsapp_check(lines, drifts, "22a", "DEV", DEV_BACKEND_URL, read_env_file_value(DEV_ENV_FILE, "WHATSAPP_VERIFY_TOKEN"),
                          read_env_file_value(DEV_ENV_FILE, "WHATSAPP_ACCESS_TOKEN"), read_env_file_value(DEV_ENV_FILE, "WHATSAPP_PHONE_NUMBER_ID"),
                          "kevin-backend-dev.service")
    render_whatsapp_check(lines, drifts, "22b", "PRODUCTION", BACKEND_URL, os.environ.get("WHATSAPP_VERIFY_TOKEN"),
                          os.environ.get("WHATSAPP_ACCESS_TOKEN"), os.environ.get("WHATSAPP_PHONE_NUMBER_ID"),
                          "kevin-backend.service")

    render_inbound_email_check(lines, drifts, "23a", "DEV", DEV_BACKEND_URL)
    render_inbound_email_check(lines, drifts, "23b", "PRODUCTION", BACKEND_URL)

    render_gotenberg_check(lines, drifts, "24", "SHARED — both environments")
    render_elevenlabs_check(lines, drifts, "25", "SHARED — both environments")
    render_server_basics_check(lines, drifts, "26", "SHARED — both environments")
    render_monid_check(lines, drifts, "27", "SHARED — both environments")

    # ── Summary ───────────────────────────────────────────────────────────────
    tag = "DRIFT" if drifts else "OK"
    lines.append(f"## Summary: {tag}")
    lines.append(
        "(Dev: 1a,2a,5a,11a,12a,13a,14a,15a,16a,17a,18a,22a,23a · "
        "Production: 1b,11b,12b,13b,14b,17b,22b,23b · "
        "Shared: 8,20,21,24,25,26,27. Production has no test accounts by design, "
        "so account-based checks run on dev only.)"
    )
    if drifts:
        for d in drifts:
            lines.append(f"- ⚠ {d}")
    else:
        lines.append("- all checks pass")

    full_body = "\n".join(lines)
    dev_checks, shared_checks, production_checks = parse_report_sections(lines)
    body, html_body, n_problems = build_compact_report(now_utc, dev_checks, shared_checks, production_checks)
    if drifts and not n_problems:
        # A drift without a ⚠ line in any check body: fall back to the full report.
        body, html_body = full_body, None
    state = f"{n_problems or len(drifts)} problem{'s' if (n_problems or len(drifts)) != 1 else ''}" if drifts or n_problems else "all OK"
    subject = f"metatron: {state} · {today.strftime('%Y-%m-%d')}"

    if os.environ.get("E2E_DRY_RUN"):
        # Manual test runs: print the report instead of emailing it.
        print(body)
        if os.environ.get("E2E_FULL"):
            print(full_body)
        print(f"(dry run, not sent: {subject})")
        return
    send_report(subject, body, html_body)
    print(f"Sent: {subject}")


if __name__ == "__main__":
    main()
