"use client";

import { useCallback, useEffect, useState } from "react";
import { API_BASE, authHeaders, authJsonHeaders } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import MetatronLoader from "@/components/MetatronLoader";
import AdminHeader from "@/components/admin/AdminHeader";

type Provider = {
  provider: string;
  label: string;
  warn_at: number;
  monthly_limit: number | null;
  balance: number | null;
  total: number | null;
  month_spend: number | null;
  resets_at: string | null;
  plan: string | null;
  checked_at: string | null;
  last_error: string | null;
  headroom: number | null;
};

type Row = { key: string; cost_usd: number };
type Day = { day: string; provider: string; cost_usd: number };

type Topup = { id: string; provider: string; amount_usd: number; subject: string | null; created_at: string };

type SpendData = {
  providers: Provider[];
  days: number;
  by_provider: Row[];
  by_model: Row[];
  by_feature: Row[];
  by_plan: Row[];
  by_day: Day[];
  topups: Topup[];
};

const usd = (v: number | null | undefined, digits = 2) =>
  v == null ? "—" : `$${v.toFixed(digits)}`;

const PROVIDER_NAMES: Record<string, string> = {
  anthropic: "Claude",
  gemini: "Gemini",
  monid: "Monid",
  elevenlabs: "ElevenLabs",
  openai: "OpenAI",
};

const PLAN_NAMES: Record<string, string> = {
  free: "Free",
  basic: "Basic",
  pro: "Pro",
  platform: "Platform jobs",
};

const humanize = (k: string) => {
  const t = k.replace(/_/g, " ");
  return t.charAt(0).toUpperCase() + t.slice(1);
};

/** Readable name for a breakdown key. */
function nameFor(kind: "provider" | "plan" | "model" | "feature", key: string) {
  if (kind === "provider") return PROVIDER_NAMES[key] ?? humanize(key);
  if (kind === "plan") return PLAN_NAMES[key] ?? "Other";
  if (kind === "model") {
    const [prov, ...rest] = key.split("/");
    return `${PROVIDER_NAMES[prov] ?? prov} · ${rest.join("/")}`;
  }
  return humanize(key);
}

const money = (v: number) => (v >= 0.01 || v === 0 ? `$${v.toFixed(2)}` : `$${v.toFixed(4)}`);

const shortDate = (iso: string | null) =>
  iso ? new Date(iso).toLocaleDateString(undefined, { day: "numeric", month: "short" }) : "";

const time = (iso: string | null) =>
  iso ? new Date(iso).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" }) : "never";

function status(p: Provider): "ok" | "low" | "unknown" {
  if (p.headroom == null) return "unknown";
  return p.headroom < p.warn_at ? "low" : "ok";
}

function Meter({ value, max, label, right }: { value: number; max: number; label: string; right: string }) {
  const pct = max > 0 ? Math.min(100, (value / max) * 100) : 0;
  return (
    <div>
      <div className="flex justify-between text-xs">
        <span className="text-[var(--text-muted)]">{label}</span>
        <span className="font-mono text-[var(--text)]">{right}</span>
      </div>
      <div className="mt-1.5 h-1.5 overflow-hidden rounded-full bg-[var(--overlay-6)]">
        <div
          className={`h-full rounded-full ${pct >= 80 ? "bg-[var(--danger)]" : "bg-[var(--accent)]"}`}
          style={{ width: `${pct}%` }}
        />
      </div>
    </div>
  );
}

function ProviderCard({ p, token, onSaved }: { p: Provider; token: string; onSaved: () => void }) {
  const isEl = p.provider === "elevenlabs";
  const [warn, setWarn] = useState(String(p.warn_at));
  const [saving, setSaving] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const st = status(p);
  const changed = warn !== "" && Number(warn) !== p.warn_at;

  async function save() {
    setSaving(true);
    setErr(null);
    try {
      const res = await fetch(`${API_BASE}/api/admin/spend/${p.provider}`, {
        method: "PUT",
        headers: authJsonHeaders(token),
        body: JSON.stringify({ warn_at: Number(warn) }),
      });
      if (!res.ok) throw new Error(await res.text());
      onSaved();
    } catch (e) {
      setErr(e instanceof Error ? e.message : "Could not save");
    } finally {
      setSaving(false);
    }
  }

  const capLeft = p.monthly_limit != null && p.month_spend != null ? p.monthly_limit - p.month_spend : null;
  const capBinding = !isEl && capLeft != null && (p.balance == null || capLeft < p.balance);
  const headline = isEl ? (p.headroom == null ? "—" : `${p.headroom.toFixed(0)}%`) : usd(p.headroom);
  const sub = isEl ? "characters left" : capBinding ? "left this month" : "credit left";

  const chip =
    st === "low"
      ? "bg-[var(--overlay-6)] text-[var(--danger)]"
      : st === "ok"
        ? "bg-[var(--good-bg)] text-[var(--good)]"
        : "bg-[var(--overlay-6)] text-[var(--text-muted)]";

  return (
    <div
      className={`flex flex-col rounded-[12px] border bg-[var(--bg-card)] p-5 ${
        st === "low" ? "border-[var(--danger)]" : "border-[var(--border)]"
      }`}
    >
      <div className="flex items-center justify-between">
        <h2 className="text-sm font-medium text-[var(--text-muted)]">{p.label}</h2>
        <span className={`rounded-full px-2 py-0.5 font-mono text-[10px] uppercase tracking-wider ${chip}`}>
          {st === "low" ? "Low" : st === "ok" ? "OK" : "No data"}
        </span>
      </div>
      <div className="mt-4 text-[34px] font-semibold leading-none tracking-tight text-[var(--text)]">{headline}</div>
      <div className="mt-1.5 text-xs text-[var(--text-muted)]">{sub}</div>

      <div className="mt-5 space-y-3">
        {isEl && p.total != null && p.month_spend != null && (
          <Meter
            value={p.month_spend}
            max={p.total}
            label="Used"
            right={`${Math.round(p.month_spend).toLocaleString()} / ${Math.round(p.total).toLocaleString()}`}
          />
        )}
        {!isEl && p.monthly_limit != null && p.month_spend != null && (
          <Meter value={p.month_spend} max={p.monthly_limit} label="This month" right={`${usd(p.month_spend)} / ${usd(p.monthly_limit, 0)}`} />
        )}
        <dl className="space-y-1 text-xs">
          {capBinding && <Line k="Credit" v={usd(p.balance)} />}
          {isEl && p.plan && <Line k="Plan" v={p.plan[0].toUpperCase() + p.plan.slice(1)} />}
          {p.resets_at && <Line k="Resets" v={shortDate(p.resets_at)} />}
        </dl>
      </div>
      {p.last_error && <p className="mt-3 text-xs text-[var(--danger)]">{p.last_error}</p>}

      <div className="mt-auto pt-5">
        <div className="flex items-center gap-2 border-t border-[var(--border)] pt-4">
          <label htmlFor={`warn-${p.provider}`} className="flex-1 text-xs text-[var(--text-muted)]">
            Warn me at
          </label>
          <div className="flex items-center rounded-[10px] border border-[var(--border)] bg-[var(--bg)] px-2 focus-within:border-[var(--accent)]">
            {!isEl && <span className="text-sm text-[var(--text-muted)]">$</span>}
            <input
              id={`warn-${p.provider}`}
              type="number"
              min={0}
              step={isEl ? 1 : 0.5}
              value={warn}
              onChange={(e) => setWarn(e.target.value)}
              onKeyDown={(e) => e.key === "Enter" && changed && save()}
              className="w-14 bg-transparent py-1.5 text-right text-sm text-[var(--text)] outline-none [appearance:textfield] [&::-webkit-inner-spin-button]:appearance-none"
            />
            {isEl && <span className="text-sm text-[var(--text-muted)]">%</span>}
          </div>
          {changed && (
            <button
              onClick={save}
              disabled={saving}
              className="rounded-[10px] bg-[var(--accent)] px-3 py-1.5 text-xs font-medium text-white hover:bg-[var(--accent-hover)] disabled:opacity-50"
            >
              {saving ? "Saving" : "Save"}
            </button>
          )}
        </div>
        {err && <p className="mt-2 text-xs text-[var(--danger)]">{err}</p>}
      </div>
    </div>
  );
}

function Line({ k, v }: { k: string; v: string }) {
  return (
    <div className="flex justify-between gap-2">
      <dt className="text-[var(--text-muted)]">{k}</dt>
      <dd className="text-right text-[var(--text)]">{v}</dd>
    </div>
  );
}

function Breakdown({ title, rows, kind }: { title: string; rows: Row[]; kind: "provider" | "plan" | "model" | "feature" }) {
  const max = Math.max(0, ...rows.map((r) => r.cost_usd));
  const total = rows.reduce((s, r) => s + r.cost_usd, 0);
  return (
    <div className="rounded-[12px] border border-[var(--border)] bg-[var(--bg-card)] p-5">
      <div className="mb-4 flex items-baseline justify-between">
        <h3 className="text-sm font-medium text-[var(--text)]">{title}</h3>
        <span className="font-mono text-xs text-[var(--text-muted)]">{usd(total)}</span>
      </div>
      {rows.length === 0 && <p className="text-xs text-[var(--text-muted)]">No spend</p>}
      <ul className="space-y-3">
        {rows.slice(0, 12).map((r) => (
          <li key={r.key} title={`${r.key}: $${r.cost_usd.toFixed(4)}`}>
            <div className="flex justify-between gap-3 text-xs">
              <span className="truncate text-[var(--text)]">{nameFor(kind, r.key)}</span>
              <span className="shrink-0 font-mono text-[var(--text-muted)]">{money(r.cost_usd)}</span>
            </div>
            <div className="mt-1.5 h-1 overflow-hidden rounded-full bg-[var(--overlay-6)]">
              <div className="h-full rounded-full bg-[var(--accent)]" style={{ width: `${max ? (r.cost_usd / max) * 100 : 0}%` }} />
            </div>
          </li>
        ))}
      </ul>
    </div>
  );
}

function DailyChart({ days, n }: { days: Day[]; n: number }) {
  const totals = new Map<string, number>();
  for (const d of days) totals.set(d.day, (totals.get(d.day) ?? 0) + d.cost_usd);
  const series: { day: string; cost: number }[] = [];
  const today = new Date();
  for (let i = n - 1; i >= 0; i--) {
    const d = new Date(Date.UTC(today.getUTCFullYear(), today.getUTCMonth(), today.getUTCDate() - i));
    const key = d.toISOString().slice(0, 10);
    series.push({ day: key, cost: totals.get(key) ?? 0 });
  }
  const max = Math.max(0.01, ...series.map((s) => s.cost));
  const [hover, setHover] = useState<number | null>(null);
  const h = hover != null ? series[hover] : null;
  return (
    <div className="rounded-[12px] border border-[var(--border)] bg-[var(--bg-card)] p-5">
      <div className="mb-3 flex items-baseline justify-between">
        <h3 className="text-sm font-medium text-[var(--text)]">Per day</h3>
        <span className="font-mono text-xs text-[var(--text-muted)]">
          {h ? `${shortDate(h.day)} · ${money(h.cost)}` : `Highest ${money(max)}`}
        </span>
      </div>
      <div className="flex h-40 items-end gap-[2px]" onMouseLeave={() => setHover(null)}>
        {series.map((s, i) => (
          <div key={s.day} className="flex h-full flex-1 items-end" onMouseEnter={() => setHover(i)}>
            <div
              className={`w-full rounded-t-[4px] transition-colors ${hover === i ? "bg-[var(--accent-hover)]" : "bg-[var(--accent)]"}`}
              style={{ height: `${Math.max(s.cost > 0 ? 2 : 0, (s.cost / max) * 100)}%` }}
            />
          </div>
        ))}
      </div>
      <div className="mt-1 flex justify-between font-mono text-[10px] text-[var(--text-muted)]">
        <span>{shortDate(series[0]?.day ?? null)}</span>
        <span>{shortDate(series[series.length - 1]?.day ?? null)}</span>
      </div>
    </div>
  );
}

export default function AdminSpendPage() {
  const { token, loading: authLoading } = useAuth();
  const [data, setData] = useState<SpendData | null>(null);
  const [days, setDays] = useState(7);
  const [err, setErr] = useState<string | null>(null);
  const [refreshing, setRefreshing] = useState(false);

  const load = useCallback(async () => {
    if (!token) return;
    try {
      const res = await fetch(`${API_BASE}/api/admin/spend?days=${days}`, { headers: authHeaders(token) });
      if (!res.ok) throw new Error(await res.text());
      setData(await res.json());
      setErr(null);
    } catch (e) {
      setErr(e instanceof Error ? e.message : "Could not load");
    }
  }, [token, days]);

  useEffect(() => {
    if (!token || authLoading) return;
    load();
  }, [token, authLoading, load]);

  async function refresh() {
    if (!token) return;
    setRefreshing(true);
    try {
      await fetch(`${API_BASE}/api/admin/spend/refresh`, { method: "POST", headers: authHeaders(token) });
      await load();
    } finally {
      setRefreshing(false);
    }
  }

  const total = data ? data.by_provider.reduce((t, r) => t + r.cost_usd, 0) : 0;
  const top = data?.by_provider[0];
  const checked = data?.providers.map((p) => p.checked_at).filter(Boolean).sort().pop() ?? null;

  const header = (
    <AdminHeader
      title="Kevin Spend Console"
      action={
        <div className="flex items-center gap-3">
          {checked && <span className="text-xs text-[var(--text-muted)]">Checked {time(checked)}</span>}
          <button
            onClick={refresh}
            disabled={refreshing}
            className="rounded-[12px] border border-[var(--border)] px-3 py-1.5 text-sm text-[var(--text)] hover:bg-[var(--overlay-4)] disabled:opacity-50"
          >
            {refreshing ? "Checking…" : "Check now"}
          </button>
        </div>
      }
    />
  );

  if (!data) {
    return (
      <main>
        {header}
        <div className="p-6 md:p-10">{err ? <p className="text-sm text-[var(--danger)]">{err}</p> : <MetatronLoader />}</div>
      </main>
    );
  }

  return (
    <main className="min-w-0">
      {header}
      <div className="space-y-10 p-6 md:p-10">
        <section className="grid gap-4 sm:grid-cols-2 xl:grid-cols-4">
          {data.providers.map((p) => (
            <ProviderCard key={`${p.provider}-${p.warn_at}`} p={p} token={token!} onSaved={load} />
          ))}
        </section>

        <section className="space-y-4">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <h2 className="text-base font-semibold text-[var(--text)]">Spend</h2>
            <div className="flex rounded-[10px] border border-[var(--border)] p-0.5">
              {[7, 30].map((n) => (
                <button
                  key={n}
                  onClick={() => setDays(n)}
                  className={`rounded-[8px] px-3 py-1 text-xs transition-colors ${
                    days === n ? "bg-[var(--overlay-8)] text-[var(--text)]" : "text-[var(--text-muted)] hover:text-[var(--text)]"
                  }`}
                >
                  {n} days
                </button>
              ))}
            </div>
          </div>
          <div className="grid gap-4 sm:grid-cols-3">
            <Stat label="Total" value={usd(total)} />
            <Stat label="Per day" value={usd(total / data.days)} />
            <Stat label="Largest" value={top ? `${nameFor("provider", top.key)} · ${usd(top.cost_usd)}` : "—"} />
          </div>
          <DailyChart days={data.by_day} n={data.days} />
          <div className="grid gap-4 lg:grid-cols-2">
            <Breakdown title="By provider" rows={data.by_provider} kind="provider" />
            <Breakdown title="By plan" rows={data.by_plan} kind="plan" />
            <Breakdown title="By model" rows={data.by_model} kind="model" />
            <Breakdown title="By feature" rows={data.by_feature} kind="feature" />
          </div>
        </section>

        <Topups rows={data.topups ?? []} token={token!} onChanged={load} />
      </div>
    </main>
  );
}

function Topups({ rows, token, onChanged }: { rows: Topup[]; token: string; onChanged: () => void }) {
  const [confirm, setConfirm] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);

  async function remove(id: string) {
    setBusy(id);
    try {
      await fetch(`${API_BASE}/api/admin/spend/topups/${id}`, { method: "DELETE", headers: authHeaders(token) });
      onChanged();
    } finally {
      setBusy(null);
      setConfirm(null);
    }
  }

  return (
    <section className="space-y-4">
      <h2 className="text-base font-semibold text-[var(--text)]">Top-ups</h2>
      <div className="overflow-hidden rounded-[12px] border border-[var(--border)] bg-[var(--bg-card)]">
        {rows.length === 0 ? (
          <p className="px-5 py-4 text-sm text-[var(--text-muted)]">None yet</p>
        ) : (
          <ul>
            {rows.map((t) => (
              <li key={t.id} className="flex items-center gap-4 border-b border-[var(--border)] px-5 py-3 last:border-0">
                <span className="w-16 shrink-0 text-xs text-[var(--text-muted)]">{shortDate(t.created_at)}</span>
                <span className="w-24 shrink-0 text-sm text-[var(--text)]">{PROVIDER_NAMES[t.provider === "claude" ? "anthropic" : t.provider] ?? t.provider}</span>
                <span className="w-20 shrink-0 font-mono text-sm text-[var(--text)]">{money(t.amount_usd)}</span>
                <span className="min-w-0 flex-1 truncate text-xs text-[var(--text-muted)]">{t.subject}</span>
                {confirm === t.id ? (
                  <span className="flex shrink-0 gap-2">
                    <button
                      onClick={() => remove(t.id)}
                      disabled={busy === t.id}
                      className="rounded-[10px] bg-[var(--overlay-6)] px-3 py-1 text-xs text-[var(--danger)] hover:bg-[var(--overlay-8)] disabled:opacity-50"
                    >
                      {busy === t.id ? "Removing…" : "Remove"}
                    </button>
                    <button onClick={() => setConfirm(null)} className="px-2 py-1 text-xs text-[var(--text-muted)] hover:text-[var(--text)]">
                      Keep
                    </button>
                  </span>
                ) : (
                  <button
                    onClick={() => setConfirm(t.id)}
                    className="shrink-0 px-2 py-1 text-xs text-[var(--text-muted)] hover:text-[var(--danger)]"
                  >
                    Remove
                  </button>
                )}
              </li>
            ))}
          </ul>
        )}
      </div>
    </section>
  );
}

function Stat({ label, value }: { label: string; value: string }) {
  return (
    <div className="rounded-[12px] border border-[var(--border)] bg-[var(--bg-card)] px-5 py-4">
      <div className="text-xs text-[var(--text-muted)]">{label}</div>
      <div className="mt-1 truncate text-lg font-semibold text-[var(--text)]">{value}</div>
    </div>
  );
}
