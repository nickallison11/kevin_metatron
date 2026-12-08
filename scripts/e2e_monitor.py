#!/usr/bin/env python3
"""
metatron KVM2 end-to-end monitor
Daily health check covering all test accounts and platform features.
New feature checks are added here as features ship — one script, one report.

Current checks — checks 1-5, 9-10, 15-16 run against dev with real test
accounts ("a" suffix); production ("b" suffix) never uses the
kevin.metatron.testing+* accounts at all (a stray one from 2026-07-29 was
found on production and removed 2026-09-23 -- test accounts must never
exist there). Checks 6-8 scan one shared Gmail inbox and so run once but
are shown in both dashboard sections. Checks 11-14 need no login at all and
run identically against both environments.

  1a. Account logins (founder free/basic/pro, investor free/basic/pro,
     connector) against dev.
  1b. Auth endpoint health on production instead of a login attempt --
     confirms /auth/login is alive and correctly rejects bad credentials.
     Does NOT try to log into any named account (see the 2026-09-23 note
     above for why).
  2a-5a, 9a-10a, 15a-16a. Free/basic/pro founder profile+deck, investor
     profile, Kevin chat by tier, tier-assignment ladder, Call Intelligence
     gating -- all against dev's real test accounts.
  2b-5b, 9b-10b, 15b-16b. Rendered as an explicit N/A on production, not a
     DRIFT: every one of these fundamentally requires a specific logged-in
     test account's tier/role behavior, which can't exist on production.
     "No test accounts on production" is the correct, desired state now --
     signaling it as a daily failure for over a month (since the 2026-07-27
     dev/prod split added a "b" check for each) was the actual bug, not a
     real product regression. See project-launch-checklist memory,
     2026-09-23 entry, for the incident that surfaced this.
  6. IMAP scan (last 36h from metatron.id) [shared — reflects dev]
  7. (removed 2026-12-05: deck-expiry emails no longer exist)
  8. Weekly matches cron (founders + investors) [shared — reflects dev].
     Requires "weekly" AND "match" in the subject, not either alone -- the
     proactive single-match notification ("Kevin found a strong match for
     you") was satisfying this on its own without a real weekly digest ever
     going out, until 2026-09-23.
  8b. Weekly matches per-country coverage — one basic founder per African
     country (54) + one basic investor per US/UK/major-EU country (6),
     added 2026-08-22 to verify isLocalMonday8amWindow fires correctly
     across timezones, not just a single fixed UTC time. [shared — reflects dev]
  9a-10a. Kevin chat — Moderate tier (Haiku) and
      Complex/DeepComplex tier (Sonnet/Opus), against dev.
  11a/11b. kevin-learning cron endpoint reachable + secret-enforced
      (doesn't trigger a real run daily — that's a real LLM synthesis job,
      already scheduled weekly via its own crontab entry; this just
      confirms the route is alive and enforcing auth correctly). Needs no
      login, so it's the same real check on both environments.
  12a/12b. Subscriber counts per role/tier + Kevin chat model usage per
      tier (last 7 days) — informational, not a pass/fail check. Shown for
      dev and production separately, side by side, rather than only ever
      reflecting one environment — production genuinely reads empty/zero
      right now, dev has real numbers from actual testing. Needs no login.
  13a/13b. Telegram bot health — systemd active state + recent journald
      error count. 13a checks kevin-bot-dev.service, 13b checks
      kevin-bot.service (the real production bot). Local-only, doesn't
      call Telegram's API or need a login.
  14a/14b. Email bounce report (last 7 days) — bounce counts by email type
      and Permanent/Transient classification, plus how many Transient
      bounces were auto-retried as plaintext. Same dev/production split
      as 12a/12b, for the same reason. Needs no login.
  15a. Tier assignments — logs into all 7 dev test accounts (founder/
      founderbasic/founderpro/investor/investorbasic/investorpro/connector)
      and verifies is_basic/is_pro match what each account's name promises.
  16a. Call Intelligence gating — free and basic must get 403, pro must
      get 200 (Pro only since 2026-11-05). Started as the bug fixed in the 2026-07-28 subscription
      audit (a legacy investor bypass let free investors in).
  17a/17b. Stripe billing: /commerce/config payments switch, and the Stripe
      webhook rejecting a bad signature (400). Dev must have payments on;
      production may have them off until its Stripe account is live.
  18a. Stripe subscriptions match the database — the paid ladder accounts
      (founderbasic/founderpro/investorbasic/investorpro) are real Stripe
      test-mode subscriptions since 2026-10-23; each must have exactly one
      active Stripe subscription on the right plan and a matching active,
      future-dated plan in /subscriptions/status. Free accounts must have
      none. Uses STRIPE_SECRET_KEY from the dev env file (test key only).
  19. Paystack fully switched off — no Paystack webhook requests in the
      nginx log in the last 24h [shared]. Paystack was removed 2026-10-22.
  20. AI providers [shared] — for each Gemini/Anthropic/OpenAI key in
      either env: every model Kevin uses still exists and a one-token
      request succeeds (catches empty credits). Added 2026-10-26: Kevin's
      quiet fallbacks kept 9a/10a green while Hermes was gone and
      OpenRouter credits ran out (OpenRouter was then dropped).

Not covered here: the proactive high-value-match notification (fires once
per match the first time it crosses the score threshold, so it isn't a good
fit for a repeatable daily check against already-scored test-account
matches — verify that one manually if it's ever suspect).

Setup on KVM2:
  1. Copy to /root/e2e_monitor.py
  2. Add to crontab: 0 8 * * * . /root/.env && /usr/bin/python3 /root/e2e_monitor.py >> /root/e2e_monitor.log 2>&1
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


def check_kevin_chat(jwt, message, timeout=60, base_url=None):
    """
    Round-trips a message through /kevin/chat and returns the reply text.
    Doesn't show which model actually answered (a fallback looks the same)
    — the API doesn't expose that; check 20 tests each provider directly
    instead. What this
    does confirm: the tier's whole request pipeline (routing, tool-calling
    loop, provider call) is healthy enough to produce a real reply.
    """
    r = requests.post(
        f"{base_url or BACKEND_URL}/kevin/chat",
        json={"messages": [{"role": "user", "content": message}], "session_id": None},
        headers={"Authorization": f"Bearer {jwt}"},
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


def render_usage_report_check(lines, drifts, number, tag, base_url, cron_secret):
    """Shared body for Check 11 -- called once per environment so dev and
    production always show their own real (or genuinely zero) numbers side
    by side, instead of only ever reflecting whichever single BACKEND_URL
    happened to be configured."""
    lines.append(f"## Check {number} — Subscribers per tier + model usage (last 7 days) [{tag}]")
    try:
        report = fetch_usage_report(base_url=base_url, cron_secret=cron_secret)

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
    """Checks 2a/2b. Returns (founder_profile, days_since) for Check 7's
    email-cadence check to reuse -- only the dev run's values matter there,
    since the shared inbox currently reflects dev activity."""
    lines.append(f"## Check {number} — Free founder: Pinata reachability + profile [{tag}]")
    founder_profile = {}
    days_since = 0
    if "founder" in jwts:
        try:
            founder_profile = check_profile(jwts["founder"], base_url=base_url)
            deck_url     = founder_profile.get("pitch_deck_url", "—")
            deck_expires = founder_profile.get("deck_expires_at", "—")
            deck_count   = founder_profile.get("deck_upload_count", "—")
            ipfs_vis     = founder_profile.get("ipfs_visibility", "—")
            lines.append(f"- pitch_deck_url: {deck_url}")
            lines.append(f"- deck_expires_at: {deck_expires}")
            lines.append(f"- deck_upload_count: {deck_count}")
            lines.append(f"- ipfs_visibility: {ipfs_vis}")

            upload_date = None
            if deck_expires and deck_expires != "—":
                try:
                    exp_date = datetime.datetime.fromisoformat(
                        str(deck_expires).replace(" ", "T").split("+")[0]
                    ).date()
                    upload_date = exp_date - datetime.timedelta(days=14)
                    days_since = (today - upload_date).days
                    days_until = 14 - days_since
                    lines.append(f"- upload_date (derived): {upload_date} | day {days_since} of 14 | {days_until} days left")
                except Exception:
                    pass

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


def render_basic_founder_check(lines, drifts, number, tag, base_url, jwts):
    """Check 3a/3b."""
    lines.append(f"## Check {number} — Basic founder: subscription + permanent deck [{tag}]")
    if "founderbasic" in jwts:
        try:
            sub = check_subscription(jwts["founderbasic"], base_url=base_url)
            plan = sub.get("subscription_tier") or sub.get("subscription_plan", "—")
            lines.append(f"- subscription_plan: {plan}")
            if plan != "basic":
                drifts.append(f"founderbasic plan is '{plan}', expected 'basic' ({tag})")
                lines.append("  ⚠ DRIFT — expected 'basic'")
        except Exception as e:
            lines.append(f"- ⚠ subscription check failed: {e}")
            drifts.append(f"founderbasic subscription failed ({tag}): {e}")

        try:
            bp = check_profile(jwts["founderbasic"], base_url=base_url)
            b_expires = bp.get("deck_expires_at")
            b_vis     = bp.get("ipfs_visibility", "—")
            lines.append(f"- deck_expires_at: {b_expires} (should be null)")
            lines.append(f"- ipfs_visibility: {b_vis} (should be public)")
            if b_expires:
                drifts.append(f"founderbasic deck has expiry set ({tag}): {b_expires}")
                lines.append("  ⚠ DRIFT — basic deck should not expire")
            if b_vis != "public":
                drifts.append(f"founderbasic ipfs_visibility is '{b_vis}', expected 'public' ({tag})")
                lines.append("  ⚠ DRIFT — basic tier should have public IPFS visibility")
        except Exception as e:
            lines.append(f"- ⚠ profile check failed: {e}")
            drifts.append(f"founderbasic profile failed ({tag}): {e}")
    else:
        lines.append("- ⚠ skipped (login failed)")
    lines.append("")


def render_pro_founder_check(lines, drifts, number, tag, base_url, jwts):
    """Check 4a/4b (was Check 3b before the dev/production split)."""
    lines.append(f"## Check {number} — Pro founder: subscription plan = pro [{tag}]")
    if "founderpro" in jwts:
        try:
            sub = check_subscription(jwts["founderpro"], base_url=base_url)
            plan = sub.get("subscription_tier") or sub.get("subscription_plan", "—")
            lines.append(f"- subscription_plan: {plan}")
            if plan != "pro":
                drifts.append(f"founderpro plan is '{plan}', expected 'pro' ({tag})")
                lines.append("  ⚠ DRIFT — expected 'pro'")
        except Exception as e:
            lines.append(f"- ⚠ subscription check failed: {e}")
            drifts.append(f"founderpro subscription failed ({tag}): {e}")

        try:
            pp = check_profile(jwts["founderpro"], base_url=base_url)
            p_expires = pp.get("deck_expires_at")
            lines.append(f"- deck_expires_at: {p_expires} (should be null)")
            if p_expires:
                drifts.append(f"founderpro deck has expiry set ({tag}): {p_expires}")
                lines.append("  ⚠ DRIFT — pro deck should not expire")
        except Exception as e:
            lines.append(f"- ⚠ profile check failed: {e}")
            drifts.append(f"founderpro profile failed ({tag}): {e}")
    else:
        lines.append("- ⚠ skipped (login failed)")
    lines.append("")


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
    lines.append("## Kevin test history reset [DEV]")
    _reset_dev_kevin_history(lines, email)
    lines.append("")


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


def render_kevin_chat_check(lines, drifts, number, tag, base_url, jwts, title, message, timeout=60):
    """Checks 9a/9b and 10a/10b."""
    lines.append(f"## Check {number} — {title} [{tag}]")
    if "founderpro" in jwts:
        try:
            reply = check_kevin_chat(jwts["founderpro"], message, timeout=timeout, base_url=base_url)
            if reply.strip():
                lines.append(f"- reply received ({len(reply)} chars): ✓")
            else:
                lines.append("- ⚠ DRIFT — empty reply")
                drifts.append(f"kevin chat ({tag}) {title}: empty reply")
        except Exception as e:
            lines.append(f"- ⚠ DRIFT — request failed: {e}")
            drifts.append(f"kevin chat ({tag}) {title} failed: {e}")
    else:
        lines.append("- ⚠ skipped (founderpro login failed)")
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
            key = sub["items"]["data"][0]["price"].get("lookup_key") or ""
            plans.append(key.split("_")[0])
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


def render_paystack_gone_check(lines, drifts, number, tag):
    """Check 19: Paystack was removed 2026-10-22 but kept charging test cards
    from its side until its subscriptions and webhook URL were cleared
    (2026-10-23). Any Paystack request in the last 24h means something on
    Paystack's side is still live."""
    lines.append(f"## Check {number} — Paystack fully switched off (no webhooks in last 24h) [{tag}]")
    cutoff = datetime.datetime.now(datetime.timezone.utc) - datetime.timedelta(hours=24)
    hits = 0
    last = None
    try:
        for path in NGINX_ACCESS_LOGS:
            if not os.path.exists(path):
                continue
            with open(path, errors="replace") as f:
                for line in f:
                    if "Paystack/" not in line:
                        continue
                    m = re.search(r"\[(\d{2}/\w{3}/\d{4}:\d{2}:\d{2}:\d{2} [+-]\d{4})\]", line)
                    if not m:
                        continue
                    ts = datetime.datetime.strptime(m.group(1), "%d/%b/%Y:%H:%M:%S %z")
                    if ts >= cutoff:
                        hits += 1
                        last = max(last, ts) if last else ts
        if hits:
            lines.append(
                f"- ⚠ DRIFT — {hits} Paystack request(s) in the last 24h, latest "
                f"{last.strftime('%Y-%m-%d %H:%M')} UTC — check Paystack subscriptions and webhook URL"
            )
            drifts.append(f"Paystack still calling ({hits} requests in 24h)")
        else:
            lines.append("- no Paystack requests in the last 24h: ✓")
    except Exception as e:
        lines.append(f"- ⚠ DRIFT — Paystack log check failed: {e}")
        drifts.append(f"Paystack log check failed: {e}")
    lines.append("")


# Every model the backend calls, per provider. Keep in step with the backend
# (grep for the model names) when one is added or swapped.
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

    founder_profile, days_since = render_free_founder_check(lines, drifts, today, "2a", "DEV", DEV_BACKEND_URL, jwts_dev)
    render_na_check(lines, "2b", "PRODUCTION", "Free founder: Pinata reachability + profile")

    render_basic_founder_check(lines, drifts, "3a", "DEV", DEV_BACKEND_URL, jwts_dev)
    render_na_check(lines, "3b", "PRODUCTION", "Basic founder: subscription + permanent deck")

    render_pro_founder_check(lines, drifts, "4a", "DEV", DEV_BACKEND_URL, jwts_dev)
    render_na_check(lines, "4b", "PRODUCTION", "Pro founder: subscription plan = pro")

    render_investor_profile_check(lines, drifts, "5a", "DEV", DEV_BACKEND_URL, jwts_dev)
    render_na_check(lines, "5b", "PRODUCTION", "Investor: profile")

    # ── Check 6: IMAP scan (last 36h) ────────────────────────────────────────
    lines.append("## Check 6 — IMAP scan for metatron.id mail (last 36h) [SHARED — reflects dev]")
    try:
        recent = imap_fetch(36)
        metatron = [m for m in recent if "metatron.id" in m.get("from", "")]
        if metatron:
            for m in metatron:
                lines.append(f"- From: {m['from']} | Subject: {m['subject']} | Date: {m['date']}")
        else:
            lines.append("- (none)")
    except Exception as e:
        lines.append(f"- ⚠ IMAP error: {e}")
        drifts.append(f"IMAP error: {e}")
    lines.append("")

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

    # ── Check 8b: Weekly matches per-country coverage ──────────────────────────
    # One basic founder per African country + one basic investor per
    # US/UK/major-EU country (added 2026-08-22) to verify the local-Monday-8am
    # gate actually fires across a real spread of timezones, not just once at
    # a fixed UTC hour. Reuses the same IMAP fetch as Check 8 — matches on the
    # "To" header since all these test addresses share the one Gmail inbox via
    # plus-addressing.
    AFRICA_FOUNDER_COUNTRY_CODES = [
        "dz", "ao", "bj", "bw", "bf", "bi", "cv", "cm", "cf", "td", "km", "cg",
        "cd", "ci", "dj", "eg", "gq", "er", "sz", "et", "ga", "gm", "gh", "gn",
        "gw", "ke", "ls", "lr", "ly", "mg", "mw", "ml", "mr", "mu", "ma", "mz",
        "na", "ne", "ng", "rw", "st", "sn", "sc", "sl", "so", "za", "ss", "sd",
        "tz", "tg", "tn", "ug", "zm", "zw",
    ]
    WESTERN_INVESTOR_COUNTRY_CODES = ["us", "gb", "de", "fr", "nl", "ch"]
    lines.append(
        "## Check 8b — Weekly matches per-country coverage "
        "(54 African founders, 6 US/UK/EU investors) [SHARED — reflects dev]"
    )
    try:
        def received(addr_fragment):
            return any(addr_fragment in m.get("to", "").lower() for m in recent_week)

        founder_hits = [cc for cc in AFRICA_FOUNDER_COUNTRY_CODES if received(f"+founder-{cc}@")]
        investor_hits = [cc for cc in WESTERN_INVESTOR_COUNTRY_CODES if received(f"+investor-{cc}@")]
        lines.append(
            f"- founder accounts with a weekly-matches email in last 8 days: "
            f"{len(founder_hits)}/{len(AFRICA_FOUNDER_COUNTRY_CODES)}"
        )
        lines.append(
            f"- investor accounts with a weekly-matches email in last 8 days: "
            f"{len(investor_hits)}/{len(WESTERN_INVESTOR_COUNTRY_CODES)}"
        )
        missing_founders = [cc.upper() for cc in AFRICA_FOUNDER_COUNTRY_CODES if cc not in founder_hits]
        missing_investors = [cc.upper() for cc in WESTERN_INVESTOR_COUNTRY_CODES if cc not in investor_hits]
        if missing_founders:
            lines.append(f"    not yet received (founders): {', '.join(missing_founders)}")
        if missing_investors:
            lines.append(f"    not yet received (investors): {', '.join(missing_investors)}")
    except Exception as e:
        lines.append(f"- ⚠ per-country coverage check error: {e}")
    lines.append("")

    moderate_msg = (
        "What is the typical timeline for a seed-stage fintech startup to "
        "close a funding round after first meeting investors?"
    )
    deepcomplex_msg = (
        "I'm currently preparing for my seed fundraising round and would like "
        "your help thinking through several interconnected questions at once. "
        "First, how many investors should I realistically plan to include in my "
        "first outreach batch given typical response rates at the seed stage? "
        "Second, what does a healthy response and meeting-conversion rate usually "
        "look like for fintech founders at this stage? Third, how long should I "
        "expect the overall process to take, from the very first investor contact "
        "through to a signed term sheet? And finally, what are the most common "
        "reasons seed-stage fintech deals tend to fall through during diligence?"
    )
    reset_dev_kevin_history(lines, DEV_ACCOUNTS["founderpro"][0])
    render_kevin_chat_check(lines, drifts, "9a", "DEV", DEV_BACKEND_URL, jwts_dev,
                             "Kevin chat, Moderate tier (Haiku)", moderate_msg)
    render_na_check(lines, "9b", "PRODUCTION", "Kevin chat, Moderate tier (Haiku)")

    render_kevin_chat_check(lines, drifts, "10a", "DEV", DEV_BACKEND_URL, jwts_dev,
                             "Kevin chat, DeepComplex tier (Opus)", deepcomplex_msg, timeout=90)
    render_na_check(lines, "10b", "PRODUCTION", "Kevin chat, DeepComplex tier (Opus)")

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
    render_na_check(lines, "15b", "PRODUCTION", "Tier assignments (founder/investor free-basic-pro ladder)")

    render_call_intelligence_gating_check(lines, drifts, "16a", "DEV", DEV_BACKEND_URL, DEV_TEST_PASSWORD)
    render_na_check(lines, "16b", "PRODUCTION", "Call Intelligence gating (free/basic=403, pro=200)")

    # ── Checks 17-19: Stripe billing (the only payment provider since 2026-10-22)
    render_stripe_endpoint_check(lines, drifts, "17a", "DEV", DEV_BACKEND_URL, payments_required=True)
    render_stripe_endpoint_check(lines, drifts, "17b", "PRODUCTION", BACKEND_URL, payments_required=False)

    render_stripe_sync_check(lines, drifts, "18a", "DEV", DEV_BACKEND_URL, jwts_dev)
    render_na_check(lines, "18b", "PRODUCTION", "Stripe subscriptions match the database")

    render_paystack_gone_check(lines, drifts, "19", "SHARED — both environments")

    render_ai_providers_check(lines, drifts, "20", "SHARED — both environments")

    render_security_updates_check(lines, drifts, "21", "SHARED — both environments")

    # ── Summary ───────────────────────────────────────────────────────────────
    tag = "DRIFT" if drifts else "OK"
    lines.append(f"## Summary: {tag}")
    lines.append(
        "(15 checks on [DEV]: 1a,2a,3a,4a,5a,9a,10a,11a,12a,13a,14a,15a,16a,17a,18a · "
        "15 on [PRODUCTION]: 1b,2b,3b,4b,5b,9b,10b,11b,12b,13b,14b,15b,16b,17b,18b · "
        "5 [SHARED] shown in both: 6,8,19,20,21 · 20 checks per environment)"
    )
    if drifts:
        for d in drifts:
            lines.append(f"- ⚠ {d}")
    else:
        lines.append("- all checks pass")

    body = "\n".join(lines)
    subject = f"{today.strftime('%Y-%m-%d')} | metatron e2e monitor | {tag}"

    try:
        dev_checks, shared_checks, production_checks = parse_report_sections(lines)
        html_body = render_html_report(now_utc, tag, dev_checks, shared_checks, production_checks)
    except Exception as e:
        # The plain-text body is the source of truth; a rendering bug in the
        # HTML layer should never cost Nick the actual report.
        print(f"HTML render failed, sending plain-text only: {e}")
        html_body = None

    send_report(subject, body, html_body)
    print(f"Sent: {subject}")


if __name__ == "__main__":
    main()
