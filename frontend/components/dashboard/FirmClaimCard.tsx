"use client";

// "Is this you?" (2026-12-14): a firm or startup in metatron's list at the
// account's email or website domain that nobody has claimed. Claimed at
// once when the account email is at that domain, else with a code sent to
// a work address there.

import { useEffect, useState } from "react";
import { API_BASE, authHeaders, authJsonHeaders } from "@/lib/api";

type Suggestion = { id: string; name: string; domain: string; website: string | null; instant: boolean };

const btn = "inline-flex min-h-10 items-center justify-center rounded-[10px] px-4 text-[13px] font-semibold disabled:opacity-60";
const primary = `${btn} bg-metatron-accent text-white hover:bg-metatron-accent-hover`;
const secondary = `${btn} border border-[var(--overlay-12)] text-[var(--text)] hover:bg-[var(--overlay-4)]`;
const input =
  "min-h-10 w-full rounded-[10px] border border-[var(--border)] bg-[var(--bg)] px-3 text-sm text-[var(--text)] outline-none focus:border-metatron-accent sm:w-64";

const dismissKey = (id: string) => `metatron_claim_dismissed_${id}`;

export function FirmClaimCard({ token }: { token: string | null }) {
  const [s, setS] = useState<Suggestion | null>(null);
  const [email, setEmail] = useState("");
  const [code, setCode] = useState("");
  const [sent, setSent] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [done, setDone] = useState(false);

  useEffect(() => {
    if (!token) return;
    fetch(`${API_BASE}/firm-claim`, { headers: authHeaders(token) })
      .then((r) => (r.ok ? (r.json() as Promise<{ suggestions: Suggestion[] }>) : null))
      .then((d) => setS(d?.suggestions.find((x) => !localStorage.getItem(dismissKey(x.id))) ?? null))
      .catch(() => null);
  }, [token]);

  if (!token || !s) return null;

  async function call(path: string, body?: object) {
    setBusy(true);
    setError(null);
    const r = await fetch(`${API_BASE}/firm-claim/${s!.id}${path}`, {
      method: "POST",
      headers: body ? authJsonHeaders(token!) : authHeaders(token!),
      body: body ? JSON.stringify(body) : undefined,
    }).catch(() => null);
    setBusy(false);
    if (r?.ok) return true;
    setError((await r?.text().catch(() => "")) || "That didn't work. Please try again.");
    return false;
  }

  async function claimed() {
    setDone(true);
    // Matches, intros and profile details now belong to this account.
    setTimeout(() => window.location.reload(), 1200);
  }

  if (done) {
    return (
      <div className="rounded-[var(--radius)] border border-[var(--border)] bg-[var(--bg-card)] p-5">
        <p className="font-semibold text-[var(--good)]">{s.name} is yours</p>
      </div>
    );
  }

  return (
    <div className="rounded-[var(--radius)] border border-metatron-accent/35 bg-[var(--bg-card)] p-5">
      <p className="font-mono text-[11px] uppercase tracking-[0.14em] text-[var(--text-muted)]">Is this you?</p>
      <p className="mt-1.5 text-[17px] font-semibold">{s.name}</p>
      <p className="text-sm text-[var(--text-muted)]">{s.domain}</p>

      {s.instant ? (
        <div className="mt-4 flex flex-wrap gap-2.5">
          <button type="button" disabled={busy} onClick={async () => (await call("")) && claimed()} className={primary}>
            Claim {s.name}
          </button>
          <button
            type="button"
            onClick={() => {
              localStorage.setItem(dismissKey(s.id), "1");
              setS(null);
            }}
            className={secondary}
          >
            Not me
          </button>
        </div>
      ) : !sent ? (
        <form
          className="mt-4 flex flex-wrap gap-2.5"
          onSubmit={async (e) => {
            e.preventDefault();
            if (await call("/code", { email })) setSent(true);
          }}
        >
          <input
            type="email"
            required
            value={email}
            onChange={(e) => setEmail(e.target.value)}
            placeholder={`you@${s.domain}`}
            aria-label="Work email"
            className={input}
          />
          <button type="submit" disabled={busy} className={primary}>
            Send code
          </button>
          <button
            type="button"
            onClick={() => {
              localStorage.setItem(dismissKey(s.id), "1");
              setS(null);
            }}
            className={secondary}
          >
            Not me
          </button>
        </form>
      ) : (
        <form
          className="mt-4 flex flex-wrap gap-2.5"
          onSubmit={async (e) => {
            e.preventDefault();
            if (await call("/confirm", { email, code })) claimed();
          }}
        >
          <input
            inputMode="numeric"
            autoComplete="one-time-code"
            required
            value={code}
            onChange={(e) => setCode(e.target.value)}
            placeholder="6-digit code"
            aria-label={`Code sent to ${email}`}
            className={input}
          />
          <button type="submit" disabled={busy} className={primary}>
            Confirm
          </button>
          <button type="button" disabled={busy} onClick={() => { setSent(false); setCode(""); }} className={secondary}>
            Change email
          </button>
        </form>
      )}
      {sent && <p className="mt-2 text-sm text-[var(--text-muted)]">Code sent to {email}</p>}
      {error && <p className="mt-2 text-sm text-[var(--danger)]">{error}</p>}
    </div>
  );
}
