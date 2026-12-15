"use client";

import { useCallback, useEffect, useState } from "react";
import { API_BASE, authHeaders, authJsonHeaders } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import MetatronLoader from "@/components/MetatronLoader";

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

type SpendData = {
  providers: Provider[];
  days: number;
  by_provider: Row[];
  by_model: Row[];
  by_feature: Row[];
  by_plan: Row[];
  by_day: Day[];
};

const usd = (v: number | null | undefined, digits = 2) =>
  v == null ? "—" : `$${v.toFixed(digits)}`;

const shortDate = (iso: string | null) =>
  iso ? new Date(iso).toLocaleDateString(undefined, { day: "numeric", month: "short" }) : "";

const time = (iso: string | null) =>
  iso ? new Date(iso).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" }) : "never";

function status(p: Provider): "ok" | "low" | "unknown" {
  if (p.headroom == null) return "unknown";
  return p.headroom < p.warn_at ? "low" : "ok";
}

function ProviderCard({ p, token, onSaved }: { p: Provider; token: string; onSaved: () => void }) {
  const isEl = p.provider === "elevenlabs";
  const [warn, setWarn] = useState(String(p.warn_at));
  const [saving, setSaving] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const st = status(p);
  const changed = Number(warn) !== p.warn_at;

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

  const headline = isEl
    ? p.headroom == null
      ? "—"
      : `${p.headroom.toFixed(0)}%`
    : usd(p.headroom);

  const chip =
    st === "low"
      ? "bg-[var(--overlay-6)] text-[var(--danger)]"
      : st === "ok"
        ? "bg-[var(--good-bg)] text-[var(--good)]"
        : "bg-[var(--overlay-6)] text-[var(--text-muted)]";

  return (
    <div className="rounded-[12px] border border-[var(--border)] bg-[var(--bg-card)] p-5">
      <div className="flex items-center justify-between">
        <h2 className="text-sm font-semibold text-[var(--text)]">{p.label}</h2>
        <span className={`rounded-full px-2 py-0.5 font-mono text-[10px] uppercase tracking-wider ${chip}`}>
          {st === "low" ? "Low" : st === "ok" ? "OK" : "No data"}
        </span>
      </div>
      <div className="mt-3 text-3xl font-semibold text-[var(--text)]">{headline}</div>
      <div className="mt-0.5 text-xs text-[var(--text-muted)]">{isEl ? "characters left" : "left"}</div>

      <dl className="mt-4 space-y-1 text-xs">
        {isEl ? (
          <>
            <Line k="Used" v={p.month_spend != null && p.total != null ? `${Math.round(p.month_spend).toLocaleString()} of ${Math.round(p.total).toLocaleString()}` : "—"} />
            <Line k="Plan" v={p.plan ?? "—"} />
          </>
        ) : (
          <>
            {p.provider !== "monid" && <Line k="Credit" v={usd(p.balance)} />}
            {p.monthly_limit != null && <Line k="This month" v={`${usd(p.month_spend)} of ${usd(p.monthly_limit, 0)}`} />}
          </>
        )}
        {p.resets_at && <Line k="Resets" v={shortDate(p.resets_at)} />}
        <Line k="Checked" v={time(p.checked_at)} />
      </dl>
      {p.last_error && <p className="mt-2 text-xs text-[var(--danger)]">{p.last_error}</p>}

      <div className="mt-4 flex items-end gap-2 border-t border-[var(--border)] pt-4">
        <label className="flex-1 text-xs text-[var(--text-muted)]">
          Warn me at {isEl ? "(% left)" : "($)"}
          <input
            type="number"
            min={0}
            step={isEl ? 1 : 0.5}
            value={warn}
            onChange={(e) => setWarn(e.target.value)}
            className="mt-1 w-full rounded-[8px] border border-[var(--border)] bg-transparent px-2 py-1.5 text-sm text-[var(--text)]"
          />
        </label>
        <button
          onClick={save}
          disabled={!changed || saving || warn === ""}
          className="rounded-[12px] bg-metatron-accent px-3 py-1.5 text-sm text-white disabled:opacity-40"
        >
          {saving ? "Saving" : "Save"}
        </button>
      </div>
      {err && <p className="mt-2 text-xs text-[var(--danger)]">{err}</p>}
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

function Breakdown({ title, rows }: { title: string; rows: Row[] }) {
  const max = Math.max(0, ...rows.map((r) => r.cost_usd));
  const total = rows.reduce((s, r) => s + r.cost_usd, 0);
  return (
    <div className="rounded-[12px] border border-[var(--border)] bg-[var(--bg-card)] p-5">
      <div className="mb-3 flex items-baseline justify-between">
        <h3 className="text-sm font-semibold text-[var(--text)]">{title}</h3>
        <span className="font-mono text-xs text-[var(--text-muted)]">{usd(total)}</span>
      </div>
      {rows.length === 0 && <p className="text-xs text-[var(--text-muted)]">No spend</p>}
      <ul className="space-y-2">
        {rows.slice(0, 12).map((r) => (
          <li key={r.key} title={`${r.key}: $${r.cost_usd.toFixed(4)}`}>
            <div className="flex justify-between gap-3 text-xs">
              <span className="truncate text-[var(--text)]">{r.key}</span>
              <span className="shrink-0 font-mono text-[var(--text-muted)]">{usd(r.cost_usd, r.cost_usd < 0.1 ? 4 : 2)}</span>
            </div>
            <div className="mt-1 h-1.5 rounded-full bg-[var(--overlay-4)]">
              <div className="h-1.5 rounded-full bg-metatron-accent" style={{ width: `${max ? (r.cost_usd / max) * 100 : 0}%` }} />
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
        <h3 className="text-sm font-semibold text-[var(--text)]">Spend per day</h3>
        <span className="font-mono text-xs text-[var(--text-muted)]">
          {h ? `${shortDate(h.day)} · ${usd(h.cost, 4)}` : `max ${usd(max)}`}
        </span>
      </div>
      <div className="flex h-32 items-end gap-[2px]" onMouseLeave={() => setHover(null)}>
        {series.map((s, i) => (
          <div key={s.day} className="flex h-full flex-1 items-end" onMouseEnter={() => setHover(i)}>
            <div
              className={`w-full rounded-t-[4px] ${hover === i ? "bg-metatron-accent-hover" : "bg-metatron-accent"}`}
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

  if (!data) {
    return <div className="p-8 md:p-10">{err ? <p className="text-sm text-[var(--danger)]">{err}</p> : <MetatronLoader />}</div>;
  }

  return (
    <div className="space-y-8 p-6 md:p-10">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <h1 className="text-xl font-semibold text-[var(--text)]">Kevin Spend Console</h1>
        <button
          onClick={refresh}
          disabled={refreshing}
          className="rounded-[12px] border border-[var(--border)] px-3 py-1.5 text-sm text-[var(--text)] hover:bg-[var(--overlay-4)] disabled:opacity-50"
        >
          {refreshing ? "Checking" : "Check now"}
        </button>
      </div>

      <div className="grid gap-4 sm:grid-cols-2 xl:grid-cols-4">
        {data.providers.map((p) => (
          <ProviderCard key={`${p.provider}-${p.warn_at}`} p={p} token={token!} onSaved={load} />
        ))}
      </div>

      <div className="space-y-4">
        <div className="flex items-center gap-1">
          {[7, 30].map((n) => (
            <button
              key={n}
              onClick={() => setDays(n)}
              className={`rounded-[8px] px-3 py-1 text-xs ${days === n ? "bg-[var(--overlay-8)] text-[var(--text)]" : "text-[var(--text-muted)] hover:text-[var(--text)]"}`}
            >
              {n} days
            </button>
          ))}
        </div>
        <DailyChart days={data.by_day} n={data.days} />
        <div className="grid gap-4 lg:grid-cols-2">
          <Breakdown title="By provider" rows={data.by_provider} />
          <Breakdown title="By plan" rows={data.by_plan} />
          <Breakdown title="By model" rows={data.by_model} />
          <Breakdown title="By feature" rows={data.by_feature} />
        </div>
      </div>
    </div>
  );
}
