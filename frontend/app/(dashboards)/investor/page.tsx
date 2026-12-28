"use client";

import { getCached } from "@/lib/getCached";
import Link from "next/link";
import { useCallback, useEffect, useState } from "react";
import { MatchSpotlight } from "@/components/dashboard/MatchSpotlight";
import { NextStep, type Step } from "@/components/dashboard/NextStep";
import { MatchDialog } from "@/components/match/MatchDialog";
import { MatchLink } from "@/components/match/MatchLink";
import { API_BASE, authHeaders } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import type { MeResponse } from "@/lib/me";
import { LogoTile } from "@/components/LogoTile";
import { YourDeals, column, type Deal } from "@/components/dashboard/YourDeals";
import GetStartedChecklist, { showGetStarted } from "@/components/onboarding/GetStartedChecklist";
import { FirmClaimCard } from "@/components/dashboard/FirmClaimCard";
import { CriteriaChip, type Criteria } from "@/components/match/Criteria";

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
  own_contact?: boolean;
  criteria?: Criteria | null;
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
  const [openMatch, setOpenMatch] = useState<string | null>(null);
  const [step, setStep] = useState<Step | null>(null);

  const loadDeals = useCallback(async () => {
    if (!token) return;
    const res = await fetch(`${API_BASE}/kevin-matches/deals`, { headers: authHeaders(token) }).catch(() => null);
    setDeals(res?.ok ? ((await res.json()) as Deal[]) : []);
  }, [token]);

  const loadStep = useCallback(async () => {
    if (token) setStep(await getCached<Step>("/next-step", token));
  }, [token]);

  const load = useCallback(async () => {
    if (!token) return;
    const get = (path: string) => getCached<unknown>(path, token);
    const [m, ip, prof, reqs] = await Promise.all([
      get("/auth/me"),
      get("/investor-profile"),
      get("/uploads/logo"),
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
    void loadStep();
  }, [load, loadDeals, loadStep]);

  // Links in emails and messages open one match here: /investor?match=<id>.
  useEffect(() => {
    const id = new URLSearchParams(window.location.search).get("match");
    if (id) setOpenMatch(id);
  }, []);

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
            {requests && requests.length > 0 && (
              <a href="#requests" className={`${chip} hover:text-[var(--text)]`}>
                <b className="text-[var(--text)]">{requests.length}</b> waiting on you
              </a>
            )}
            {deals && openIntros > 0 && (
              <a href="#deals" className={`${chip} hover:text-[var(--text)]`}>
                <b className="text-[var(--text)]">{openIntros}</b> open {openIntros === 1 ? "intro" : "intros"}
              </a>
            )}
            {newMatches != null && newMatches > 0 && (
              <Link href="/investor/startups?mine=1" className={`${chip} hover:text-[var(--text)]`}>
                <b className="text-[var(--text)]">{newMatches}</b> new this week
              </Link>
            )}
            {rating && (
              <Link href="/investor/profile#reviews" className={`${chip} hover:text-[var(--text)]`}>
                <b className="text-[var(--star)]">★ {rating.avg.toFixed(1)}</b> founder rating
              </Link>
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

        <FirmClaimCard token={token} />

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
            matchesHref="/investor/startups?mine=1"
            matchesTitle="See your first founders"
            connectHref="/investor/kevin"
          />
        )}

        {requests && requests.length > 0 && (
        <section id="requests" className="flex scroll-mt-6 flex-col gap-3">
          <div className="flex items-baseline justify-between gap-2">
            <h2 className="flex items-center gap-2 text-base font-semibold">
              Waiting on you
              {requests && requests.length > 0 && (
                <span className="rounded-full bg-metatron-accent px-2 py-0.5 text-[11px] font-semibold text-white">{requests.length}</span>
              )}
            </h2>
          </div>
          {requests.map((r) => {
              const company = r.company_name || "A founder";
              return (
                <article key={r.id} className={`${card} border-metatron-accent/40 md:flex-row md:flex-wrap md:items-center`}>
                  <LogoTile name={company} url={r.logo_url} />
                  <div className="flex min-w-0 flex-1 basis-72 flex-col gap-1">
                    <div className="flex flex-wrap items-center gap-2.5">
                      <Link href={`/investor/startups/${r.for_user_id}`} className="font-serif text-[21px] font-normal text-[var(--text)] hover:underline">
                        {company}
                      </Link>
                      {!r.own_contact && <CriteriaChip criteria={r.criteria} />}
                      {r.angel_score != null && <span className="text-[13px] text-[var(--text-muted)]">Angel Score {r.angel_score}</span>}
                    </div>
                    <span className="text-[13px] text-[var(--text-muted)]">
                      {[r.sector, r.stage, r.country, `requested ${ago(r.intro_requested_at)}`].filter(Boolean).join(" · ")}
                    </span>
                    {r.one_liner && <span className="text-sm text-[var(--text-muted)]">{r.one_liner}</span>}
                  </div>
                  <MatchLink href={`/investor/startups/${r.for_user_id}`} onOpen={() => setOpenMatch(r.id)} className={btnPrimary}>
                    Review
                  </MatchLink>
                </article>
              );
            })}
        </section>
        )}

        {!checklist && step && requests?.length === 0 && <NextStep step={step} me={me} base="/investor" onMatch={setOpenMatch} />}

        <MatchSpotlight token={token} allHref="/investor/startups?mine=1" onIntroRequested={loadDeals} onCount={setNewMatches} emptyText="Kevin brings new founders every week. Sharpen your thesis to get better picks." />

        <div id="deals" className="scroll-mt-6">
          <YourDeals deals={deals} base="/investor/startups/" otherSide="Founder" />
        </div>
      </section>
      <MatchDialog
        matchId={openMatch}
        token={token}
        onClose={() => setOpenMatch(null)}
        onChange={(status) => {
          if (status === "accepted" || status === "declined") {
            setRequests((prev) => (prev ?? []).filter((x) => x.id !== openMatch));
            void loadDeals();
          }
          void loadStep();
        }}
      />
    </main>
  );
}
