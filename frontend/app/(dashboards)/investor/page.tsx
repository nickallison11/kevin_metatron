"use client";

import Link from "next/link";
import { useCallback, useEffect, useState } from "react";
import { MatchSpotlight } from "@/components/dashboard/MatchSpotlight";
import { API_BASE, authHeaders, authJsonHeaders } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import type { MeResponse } from "@/lib/me";
import { LogoTile } from "@/components/LogoTile";
import GetStartedChecklist, { showGetStarted } from "@/components/onboarding/GetStartedChecklist";

type Deal = {
  id: string;
  other_user_id: string;
  direction: "sent" | "received";
  status: "requested" | "connected" | "declined" | "passed";
  requested_at: string;
  updated_at: string;
  name: string | null;
  one_liner: string | null;
  stage: string | null;
  sector: string | null;
  country: string | null;
  angel_score: number | null;
  logo_url: string | null;
  outcome: string | null;
  outcome_reason: string | null;
};

// What the investor told Kevin that closes a deal, and how each reads.
const CLOSING: Record<string, string> = { investing: "Invested", passed: "Passed", declined: "Passed", poor_match: "Passed", no_meeting: "No meeting" };
const OPEN_OUTCOME: Record<string, string> = { met: "Met", good_match: "Good fit", follow_up: "Following up", not_met_yet: "Not met yet" };
const REASON: Record<string, string> = {
  too_early: "too early",
  too_late: "too late",
  sector: "sector",
  ticket_size: "cheque size",
  traction: "traction",
  team: "team",
  geography: "geography",
  not_now: "not now",
};

function column(d: Deal): "requested" | "connected" | "closed" {
  if (d.status === "declined" || d.status === "passed" || (d.outcome && CLOSING[d.outcome])) return "closed";
  return d.status === "connected" ? "connected" : "requested";
}

function dealNote(d: Deal): string {
  const col = column(d);
  if (col === "requested") return `Requested ${ago(d.requested_at)}`;
  if (col === "connected") return d.outcome && OPEN_OUTCOME[d.outcome] ? OPEN_OUTCOME[d.outcome] : `Connected ${ago(d.updated_at)}`;
  const label = d.outcome && CLOSING[d.outcome] ? CLOSING[d.outcome] : d.status === "declined" ? "Founder declined" : "You passed";
  const why = d.outcome_reason && REASON[d.outcome_reason];
  return why ? `${label} · ${why}` : label;
}

type Request = {
  id: string;
  for_user_id: string;
  score: number;
  intro_requested_at: string;
  company_name: string | null;
  one_liner: string | null;
  stage: string | null;
  sector: string | null;
  country: string | null;
  angel_score: number | null;
  deck_url: string | null;
  intro_accepted_at: string | null;
  intro_passed_at: string | null;
  logo_url?: string | null;
};

type InvestorProfile = {
  firm_name?: string | null;
  investment_thesis?: string | null;
  bio?: string | null;
  sectors?: string[] | null;
  stages?: string[] | null;
  ticket_size_min?: number | null;
  ticket_size_max?: number | null;
  country?: string | null;
};

const card = "flex flex-col gap-3 rounded-[var(--radius)] border border-[var(--border)] bg-[var(--bg-card)] p-5 shadow-[var(--card-shadow)]";
const eyebrow = "font-mono text-[11px] uppercase tracking-[0.14em] text-[var(--text-muted)]";
const btn =
  "inline-flex min-h-10 items-center justify-center rounded-[10px] border border-[var(--overlay-12)] px-4 text-[13px] font-medium text-[var(--text)] hover:bg-[var(--overlay-4)] disabled:opacity-50";
const btnPrimary =
  "inline-flex min-h-10 items-center justify-center rounded-[10px] bg-metatron-accent px-4 text-[13px] font-semibold text-white hover:bg-metatron-accent-hover disabled:opacity-50";

function greeting(): string {
  const h = new Date().getHours();
  return h < 12 ? "Good morning" : h < 18 ? "Good afternoon" : "Good evening";
}

function ago(iso: string): string {
  const days = Math.floor((Date.now() - new Date(iso).getTime()) / 86400000);
  if (days <= 0) return "today";
  if (days === 1) return "yesterday";
  return `${days} days ago`;
}

const chip = "rounded-full border border-[var(--border)] bg-[var(--bg-card)] px-3 py-1.5 text-[13px] text-[var(--text-muted)]";

export default function InvestorDashboardPage() {
  const { token, loading } = useAuth("INVESTOR");
  const [me, setMe] = useState<MeResponse | null>(null);
  const [profile, setProfile] = useState<InvestorProfile | null>(null);
  const [logo, setLogo] = useState<string | null>(null);
  const [deals, setDeals] = useState<Deal[] | null>(null);
  const [requests, setRequests] = useState<Request[] | null>(null);
  const [newMatches, setNewMatches] = useState<number | null>(null);
  const [rating, setRating] = useState<{ avg: number; n: number } | null>(null);
  const [busy, setBusy] = useState<string | null>(null);

  const loadDeals = useCallback(async () => {
    if (!token) return;
    const res = await fetch(`${API_BASE}/kevin-matches/deals`, { headers: authHeaders(token) }).catch(() => null);
    setDeals(res?.ok ? ((await res.json()) as Deal[]) : []);
  }, [token]);

  const load = useCallback(async () => {
    if (!token) return;
    const get = (path: string) => fetch(`${API_BASE}${path}`, { headers: authHeaders(token) }).then((r) => (r.ok ? r.json() : null)).catch(() => null);
    const [m, ip, prof, reqs] = await Promise.all([
      get("/auth/me"),
      get("/investor-profile"),
      get("/profile"),
      get("/kevin-matches/received-intros"),
    ]);
    const meRow = m as MeResponse | null;
    setMe(meRow);
    setProfile(ip as InvestorProfile | null);
    setLogo((prof as { logo_url?: string | null } | null)?.logo_url ?? null);
    setRequests(((reqs as Request[] | null) ?? []).filter((r) => !r.intro_accepted_at && !r.intro_passed_at));
    if (meRow?.id) {
      const sums = (await get("/investor-profile/review-summaries")) as { investor_user_id: string; review_count: number; avg_stars: number | null }[] | null;
      const mine = (sums ?? []).find((s) => s.investor_user_id === meRow.id);
      setRating(mine && mine.avg_stars != null ? { avg: mine.avg_stars, n: mine.review_count } : null);
    }
  }, [token]);

  useEffect(() => {
    void load();
    void loadDeals();
  }, [load, loadDeals]);

  async function answer(r: Request, accept: boolean) {
    if (!token) return;
    setBusy(r.id);
    try {
      const res = await fetch(`${API_BASE}/kevin-matches/${r.id}/${accept ? "accept-intro" : "pass-intro"}`, {
        method: "POST",
        headers: authJsonHeaders(token),
      });
      if (res.ok) {
        setRequests((prev) => (prev ?? []).filter((x) => x.id !== r.id));
        void loadDeals();
      }
    } finally {
      setBusy(null);
    }
  }

  function viewDeck(r: Request) {
    if (!token || !r.deck_url) return;
    // Open first so the browser doesn't block the tab, then log the view.
    window.open(r.deck_url, "_blank", "noopener");
    void fetch(`${API_BASE}/kevin-matches/${r.id}/view-deck`, { method: "POST", headers: authJsonHeaders(token) }).catch(() => {});
  }

  if (loading || !token) return null;

  const p = profile ?? {};
  const items: [string, boolean][] = [
    ["Logo", Boolean(logo)],
    ["Firm name", Boolean(p.firm_name?.trim())],
    ["Thesis", Boolean((p.investment_thesis || p.bio)?.trim())],
    ["Stages and sectors", Boolean(p.stages?.length && p.sectors?.length)],
    ["Cheque size", p.ticket_size_min != null || p.ticket_size_max != null],
    ["Country", Boolean(p.country)],
  ];
  const done = items.filter((i) => i[1]).length;
  const name = p.firm_name?.trim() || me?.first_name?.trim() || "";
  const openIntros = (deals ?? []).filter((d) => column(d) !== "closed").length;
  const thesisDone = Boolean((p.investment_thesis || p.bio)?.trim() && p.stages?.length && p.sectors?.length);
  const checklist = showGetStarted(me, thesisDone);

  return (
    <main className="min-w-0 flex-1">
      <section className="mx-auto flex max-w-5xl flex-col gap-6 p-6 md:p-10">
        <header className="flex flex-wrap items-end justify-between gap-4">
          <div className="flex flex-col gap-1">
            <span className={eyebrow}>{new Date().toLocaleDateString("en-GB", { weekday: "long", day: "numeric", month: "long" })}</span>
            <h1 className="text-[30px] font-semibold tracking-tight">
              {greeting()}
              {name ? `, ${name}` : ""}
            </h1>
          </div>
          <div className="flex flex-wrap gap-2">
            <Link href="/investor/matches?tab=requests" className={`${chip} hover:text-[var(--text)]`}>
              <b className="text-[var(--text)]">{requests?.length ?? 0}</b> waiting on you
            </Link>
            <span className={chip}>
              <b className="text-[var(--text)]">{deals ? openIntros : "…"}</b> open intros
            </span>
            {newMatches != null && (
              <span className={chip}>
                <b className="text-[var(--text)]">{newMatches}</b> new this week
              </span>
            )}
            {rating && (
              <span className={chip}>
                <b className="text-[var(--star)]">★ {rating.avg.toFixed(1)}</b> founder rating
              </span>
            )}
            {!checklist && profile && done < items.length && (
              <Link href="/investor/profile" className={`${chip} text-[var(--text)] hover:border-metatron-accent/50`}>
                Profile {done} of {items.length}
                <span className="text-[var(--text-muted)]">
                  {" "}
                  · add{" "}
                  {items
                    .filter((it) => !it[1])
                    .map((it) => it[0].toLowerCase())
                    .join(", ")}
                </span>
              </Link>
            )}
          </div>
        </header>

        {checklist && me && (
          <GetStartedChecklist
            token={token}
            me={me}
            onMe={setMe}
            main={{
              title: "Set your investment thesis",
              text: "Your thesis, sectors and stages. Kevin uses them to pick which founders to bring you.",
              href: "/investor/profile",
              cta: "Set thesis",
            }}
            mainDone={thesisDone}
            matchesHref="/investor/matches"
            matchesTitle="See your first founders"
            connectHref="/investor/kevin"
          />
        )}

        {requests && requests.length > 0 && (
        <section className="flex flex-col gap-3">
          <div className="flex items-baseline justify-between gap-2">
            <h2 className="flex items-center gap-2 text-base font-semibold">
              Waiting on you
              {requests && requests.length > 0 && (
                <span className="rounded-full bg-metatron-accent px-2 py-0.5 text-[11px] font-semibold text-white">{requests.length}</span>
              )}
            </h2>
            <Link href="/investor/matches?tab=requests" className="text-sm text-[var(--accent-fg)] hover:underline">
              All requests
            </Link>
          </div>
          {requests.slice(0, 3).map((r) => {
              const company = r.company_name || "A founder";
              return (
                <article key={r.id} className={`${card} border-metatron-accent/40 md:flex-row md:flex-wrap md:items-center`}>
                  <LogoTile name={company} url={r.logo_url} />
                  <div className="flex min-w-0 flex-1 basis-72 flex-col gap-1">
                    <div className="flex flex-wrap items-center gap-2.5">
                      <Link href={`/investor/startups/${r.for_user_id}`} className="text-base font-semibold text-[var(--text)] hover:underline">
                        {company}
                      </Link>
                      <span className="rounded-lg bg-[var(--good-bg)] px-2 py-0.5 font-mono text-xs text-[var(--good)]">{r.score}% fit</span>
                      {r.angel_score != null && <span className="text-[13px] text-[var(--text-muted)]">Angel Score {r.angel_score}</span>}
                    </div>
                    <span className="text-[13px] text-[var(--text-muted)]">
                      {[r.sector, r.stage, r.country, `requested ${ago(r.intro_requested_at)}`].filter(Boolean).join(" · ")}
                    </span>
                    {r.one_liner && <span className="text-sm text-[var(--text-muted)]">{r.one_liner}</span>}
                  </div>
                  <div className="flex flex-wrap gap-2">
                    {r.deck_url && (
                      <button type="button" onClick={() => viewDeck(r)} className={btn}>
                        View deck
                      </button>
                    )}
                    <button type="button" disabled={busy === r.id} onClick={() => void answer(r, false)} className={btn}>
                      Decline
                    </button>
                    <button type="button" disabled={busy === r.id} onClick={() => void answer(r, true)} className={btnPrimary}>
                      Accept
                    </button>
                  </div>
                </article>
              );
            })}
        </section>
        )}

        <MatchSpotlight token={token} detailBase="/investor/startups" onIntroRequested={loadDeals} onCount={setNewMatches} />

        <section className="flex flex-col gap-3">
          <h2 className="text-base font-semibold">Your deals</h2>
          {!deals ? (
            <p className="text-sm text-[var(--text-muted)]">Loading…</p>
          ) : deals.length === 0 ? (
            <p className="text-sm text-[var(--text-muted)]">No intros yet.</p>
          ) : (
            <div className="grid grid-cols-1 gap-3 md:grid-cols-3">
              {(
                [
                  ["requested", "Intro requested"],
                  ["connected", "Connected"],
                  ["closed", "Closed"],
                ] as const
              ).map(([col, title]) => {
                const rows = deals.filter((d) => column(d) === col);
                return (
                  <div key={col} className="flex flex-col gap-2 rounded-[var(--radius)] bg-[var(--overlay-3)] p-3">
                    <span className={eyebrow}>
                      {title} · {rows.length}
                    </span>
                    {rows.map((d) => {
                      const nm = d.name || "Startup";
                      return (
                        <div key={d.id} className="flex items-center gap-2.5 rounded-[10px] border border-[var(--border)] bg-[var(--bg-card)] p-2.5">
                          <LogoTile name={nm} url={d.logo_url} size={36} />
                          <div className="flex min-w-0 flex-1 flex-col">
                            <Link href={`/investor/startups/${d.other_user_id}`} className="truncate text-sm font-semibold text-[var(--text)] hover:underline">
                              {nm}
                            </Link>
                            <span className={`truncate text-xs ${col === "closed" && d.outcome === "investing" ? "text-[var(--good)]" : "text-[var(--text-muted)]"}`}>{dealNote(d)}</span>
                          </div>
                        </div>
                      );
                    })}
                  </div>
                );
              })}
            </div>
          )}
        </section>
      </section>
    </main>
  );
}
