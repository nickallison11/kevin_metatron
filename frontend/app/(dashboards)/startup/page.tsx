"use client";

import { getCached } from "@/lib/getCached";
import Link from "next/link";
import { useCallback, useEffect, useState } from "react";
import AngelScoreCard from "@/components/AngelScoreCard";
import ShareProfileCard from "@/components/ShareProfileCard";
import CommunityScoreCard from "@/components/startup/CommunityScoreCard";
import DeckActivityCard from "@/components/startup/DeckActivityCard";
import StartupReviewsCard, { type MyReview } from "@/components/startup/StartupReviewsCard";
import { btn, btnPrimary, card, eyebrow } from "@/components/startup/dashboardStyles";
import { useUpgrade } from "@/components/upgrade/UpgradeProvider";
import GetStartedChecklist, { showGetStarted } from "@/components/onboarding/GetStartedChecklist";
import { FirmClaimCard } from "@/components/dashboard/FirmClaimCard";
import { API_BASE, authJsonHeaders } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import type { MeResponse } from "@/lib/me";
import { SECTIONS, pitchProgress, sectionComplete, type Pitch } from "@/lib/pitchSections";
import { LogoTile } from "@/components/LogoTile";
import { YourDeals, type Deal } from "@/components/dashboard/YourDeals";
import { MatchDialog } from "@/components/match/MatchDialog";
import { MatchLink } from "@/components/match/MatchLink";
import { PUBLIC_URL } from "@/lib/site";
import { InvestorScoreChip, type InvestorScore } from "@/components/investor/InvestorScore";

type Match = {
  id: string;
  matched_user_id: string | null;
  match_type: string;
  score: number;
  firm_name: string | null;
  sector: string | null;
  stage: string | null;
  country: string | null;
  generated_at: string;
  first_matched_at?: string | null;
  logo_url?: string | null;
  investor_score?: InvestorScore | null;
};
type Request = {
  id: string;
  for_user_id: string;
  firm_name: string | null;
  company_name: string | null;
  intro_requested_at: string;
  intro_accepted_at: string | null;
  intro_passed_at: string | null;
};

function greeting(): string {
  const h = new Date().getHours();
  return h < 12 ? "Good morning" : h < 18 ? "Good afternoon" : "Good evening";
}

export default function StartupDashboardPage() {
  const { loading, token } = useAuth();
  const [me, setMe] = useState<MeResponse | null>(null);
  const [company, setCompany] = useState<string | null>(null);
  const [deckUrl, setDeckUrl] = useState<string | null>(null);
  const [pitch, setPitch] = useState<Pitch | null>(null);
  const [matches, setMatches] = useState<Match[] | null>(null);
  const [requests, setRequests] = useState<Request[]>([]);
  const [deals, setDeals] = useState<Deal[] | null>(null);
  const [reviews, setReviews] = useState<MyReview[] | null>(null);
  const [openMatch, setOpenMatch] = useState<string | null>(null);
  const { openUpgrade } = useUpgrade();

  const load = useCallback(async () => {
    if (!token) return;
    const get = (path: string) => getCached<unknown>(path, token);
    const [m, prof, pitches, ms, reqs, revs, ds] = await Promise.all([
      get("/auth/me"),
      get("/profile"),
      get("/pitches"),
      get("/kevin-matches"),
      get("/kevin-matches/received-intros"),
      get("/ratings/mine"),
      get("/kevin-matches/deals"),
    ]);
    setDeals((ds as Deal[] | null) ?? []);
    setMe(m as MeResponse | null);
    setCompany((prof as { company_name?: string | null } | null)?.company_name?.trim() || null);
    setDeckUrl((prof as { pitch_deck_url?: string | null } | null)?.pitch_deck_url?.trim() || null);
    setPitch(((pitches as Pitch[] | null) ?? [])[0] ?? null);
    setRequests(((reqs as Request[] | null) ?? []).filter((r) => !r.intro_accepted_at && !r.intro_passed_at));
    setReviews((revs as MyReview[] | null) ?? []);

    let list = (ms as Match[] | null) ?? [];
    setMatches(list);
    if (list.length === 0) {
      // First visit: ask Kevin to generate matches (the Matches page does the same).
      const res = await fetch(`${API_BASE}/kevin-matches`, { method: "POST", headers: authJsonHeaders(token) }).catch(() => null);
      if (res?.ok) list = (await res.json()) as Match[];
      setMatches(list);
    }
  }, [token]);

  useEffect(() => {
    void load();
  }, [load]);

  // Links in emails and messages open one match here: /startup?match=<id>.
  useEffect(() => {
    const id = new URLSearchParams(window.location.search).get("match");
    if (id) setOpenMatch(id);
  }, []);

  if (loading || !token) return null;

  const { done, missing } = pitchProgress(pitch);
  const req = requests[0];
  const investorMatches = matches ?? [];
  const weekAgo = Date.now() - 7 * 86400000;
  const newThisWeek = (matches ?? []).filter((m) => new Date(m.first_matched_at ?? m.generated_at).getTime() >= weekAgo).length;
  const name = me?.first_name?.trim() || company || "";
  // Paid founders upload a deck; Free founders fill in their pitch by hand.
  const paid = Boolean(me?.is_basic || me?.is_pro);
  const pitchDone = Boolean(deckUrl) || missing.length === 0;
  const checklist = showGetStarted(me, pitchDone);
  const publicLink = me?.id ? `${PUBLIC_URL}/startups/${me.id}` : null;

  return (
    <main className="min-w-0 flex-1">
      <section className="mx-auto flex max-w-5xl flex-col gap-5 p-6 md:p-10">
        <header className="flex flex-wrap items-end justify-between gap-3">
          <div className="flex flex-col gap-1.5">
            <span className={`${eyebrow} text-[var(--text-muted)]`}>Dashboard</span>
            <h1 className="text-[28px] font-semibold tracking-tight">
              {greeting()}
              {name ? `, ${name}` : ""}
            </h1>
          </div>
        </header>

        <FirmClaimCard token={token} />

        {/* Two columns on desktop: what to act on (left), scores (right). On a
            phone the score column sits between Kevin's next step and the rest. */}
        <div className="grid grid-cols-1 items-start gap-5 lg:grid-cols-[minmax(0,1fr)_320px] lg:grid-rows-[auto_1fr]">
        <div className="flex min-w-0 flex-col gap-4 lg:col-start-1">

        {checklist && me && (
          <GetStartedChecklist
            token={token}
            me={me}
            onMe={setMe}
            main={
              paid
                ? {
                    title: "Upload your pitch deck",
                    text: "Kevin reads it, fills in your profile and gives you your Angel Score, your investor-readiness rating.",
                    href: "/startup/profile",
                    cta: "Upload deck",
                  }
                : {
                    title: "Fill in your pitch",
                    text: "Your overview, problem and solution, market, traction and team. Kevin matches you on it.",
                    href: "/startup/profile",
                    cta: "Fill in pitch",
                  }
            }
            mainDone={pitchDone}
            matchesHref="/startup/investors?mine=1"
            matchesTitle="See your first investor matches"
            connectHref="/startup/kevin"
          />
        )}

        {req ? (
          <section id="requests" className={`${card} scroll-mt-6 border-transparent bg-[var(--feature)]`}>
            <span className={`${eyebrow} text-[var(--accent-fg)]`}>Next step from Kevin</span>
            {requests.map((r, i) => (
              <div key={r.id} className={`flex flex-wrap items-center gap-3 ${i > 0 ? "border-t border-[var(--border)] pt-3" : ""}`}>
                <div className="flex min-w-0 flex-1 basis-64 flex-col gap-1">
                  <span className={i === 0 ? "text-xl font-semibold" : "font-semibold"}>{r.firm_name || "An investor"} wants to connect with you</span>
                  {i === 0 && <span className="text-sm text-[var(--text-muted)]">Reply within 48 hours to keep momentum.</span>}
                </div>
                <MatchLink href={`/startup/investors/${r.for_user_id}`} onOpen={() => setOpenMatch(r.id)} className={i === 0 ? btnPrimary : btn}>
                  Review
                </MatchLink>
              </div>
            ))}
          </section>
        ) : checklist ? null : missing.length > 0 ? (
          <section className={`${card} border-transparent bg-[var(--feature)]`}>
            <span className={`${eyebrow} text-[var(--accent-fg)]`}>Next step from Kevin</span>
            <span className="text-xl font-semibold">
              {pitch ? `Add your ${missing[0]!.label.toLowerCase()}` : "Upload your pitch deck"}
            </span>
            <span className="text-sm text-[var(--text-muted)]">
              {pitch
                ? `${missing.length === 1 ? "It's the one section missing from your pitch" : `${missing.length} sections of your pitch are still empty`}, and investors ask about it in almost every first call.`
                : paid
                  ? "Kevin reads it, fills in your profile and pitch, and starts matching you with investors."
                  : "Kevin reads it and starts matching you with investors."}
            </span>
            <div>
              <Link href={pitch ? `/startup/profile?edit=${missing[0]!.k}` : "/startup/profile"} className={btnPrimary}>
                Open Startup Profile
              </Link>
            </div>
          </section>
        ) : (
          <section className={`${card} border-transparent bg-[var(--feature)]`}>
            <span className={`${eyebrow} text-[var(--accent-fg)]`}>Next step from Kevin</span>
            <span className="text-xl font-semibold">Your pitch is complete. Reach out to your top matches.</span>
            <div>
              <Link href="/startup/investors?mine=1" className={btnPrimary}>
                See your matches
              </Link>
            </div>
          </section>
        )}

        </div>

        <aside className="flex min-w-0 flex-col gap-4 lg:col-start-2 lg:row-span-2 lg:row-start-1">
          <AngelScoreCard token={token} />
          <CommunityScoreCard token={token} reviews={reviews} />
          <section className={`${card} p-[22px]`}>
            <div className="flex items-baseline justify-between gap-2">
              <span className={`${eyebrow} text-[var(--text-muted)]`}>Your pitch</span>
              <span className="text-[13px] text-[var(--text-muted)]">
                {done.length} of {SECTIONS.length}
              </span>
            </div>
            <div className="grid gap-1.5" style={{ gridTemplateColumns: `repeat(${SECTIONS.length}, minmax(0, 1fr))` }} role="img" aria-label={`${done.length} of ${SECTIONS.length} sections complete`}>
              {SECTIONS.map((s) => (
                <i key={s.k} className={`h-1.5 rounded ${sectionComplete(pitch, s) ? "bg-metatron-accent" : "bg-[var(--overlay-8)]"}`} />
              ))}
            </div>
            {missing.length > 0 ? (
              <span className="text-[13px] text-[var(--text-muted)]">
                Missing:{" "}
                {missing.map((s, i) => (
                  <span key={s.k}>
                    {i > 0 && ", "}
                    <Link href={`/startup/profile?edit=${s.k}`} className="font-bold text-[var(--warn)] hover:underline">
                      {s.label}
                    </Link>
                  </span>
                ))}
                .{" "}
                <Link href={`/startup/profile?edit=${missing[0]!.k}`} className="text-[var(--accent-fg)] hover:underline">
                  Add it
                </Link>
              </span>
            ) : (
              <span className="text-[13px] text-[var(--text-muted)]">Every section is complete.</span>
            )}
          </section>
          {publicLink && <ShareProfileCard link={publicLink} company={company} />}
          {!paid && (
            <section className={`${card} p-[22px]`}>
              <span className="font-serif text-[21px] leading-tight">Get more from Kevin with Basic</span>
              <span className="text-[13px] leading-relaxed text-[var(--text-muted)]">
                3 matches a week, the full Angel Score breakdown and deck upload.
              </span>
              <button type="button" onClick={openUpgrade} className={btn}>
                See Basic
              </button>
            </section>
          )}
        </aside>

        <div className="flex min-w-0 flex-col gap-4 lg:col-start-1">
          <section className={card}>
            <div className="flex items-baseline justify-between gap-2">
              <h2 className="text-base font-semibold">Top investor matches</h2>
              <span className="text-[13px] text-[var(--text-muted)]">
                {!me ? "" : paid ? `${newThisWeek} new this week · ` : "1 new match a week on Free · "}
                <Link href="/startup/investors?mine=1" className="-my-3 inline-block py-3 text-[var(--accent-fg)] hover:underline">
                  See all
                </Link>
              </span>
            </div>
            {matches === null ? (
              <p className="text-sm text-[var(--text-muted)]">Kevin is finding your best matches…</p>
            ) : investorMatches.length === 0 ? (
              <p className="text-sm text-[var(--text-muted)]">No matches yet. Complete your Startup Profile so Kevin can match you.</p>
            ) : (
              investorMatches.slice(0, 5).map((m) => {
                const firm = m.firm_name || "Investor";
                const meta = [m.sector, m.stage, m.country].filter(Boolean).join(" · ");
                const title = (
                  <MatchLink href={m.matched_user_id ? `/startup/investors/${m.matched_user_id}` : null} onOpen={() => setOpenMatch(m.id)} className="font-serif text-[21px] font-normal text-[var(--text)] hover:underline">
                    {firm}
                  </MatchLink>
                );
                return (
                  <div key={m.id} className="flex items-center justify-between gap-3 border-t border-[var(--border)] pt-3">
                    <div className="flex min-w-0 items-center gap-3">
                      <LogoTile name={firm} url={m.logo_url} size={36} />
                      <div className="flex min-w-0 flex-col">
                        <span className="truncate">{title}</span>
                        {meta && <span className="truncate text-[13px] text-[var(--text-muted)]">{meta}</span>}
                        <span>
                          <InvestorScoreChip score={m.investor_score} />
                        </span>
                      </div>
                    </div>
                    <span className="shrink-0 rounded-lg bg-[var(--good-bg)] px-2.5 py-1 font-mono text-xs text-[var(--good)]">{m.score}%</span>
                  </div>
                );
              })
            )}
          </section>

          <div id="deals" className="scroll-mt-6">
            <YourDeals deals={deals} base="/startup/investors/" otherSide="Investor" title="Your intros" />
          </div>
          <StartupReviewsCard reviews={reviews} publicLink={publicLink} company={company} />
          <DeckActivityCard token={token} hasDeck={Boolean(deckUrl)} />
        </div>
        </div>
      </section>
      <MatchDialog
        matchId={openMatch}
        token={token}
        onClose={() => setOpenMatch(null)}
        onChange={(status) => {
          if (status === "accepted" || status === "declined") {
            setRequests((prev) => prev.filter((x) => x.id !== openMatch));
            void load();
          }
          if (status === "passed") setMatches((prev) => (prev ?? []).filter((x) => x.id !== openMatch));
        }}
      />
    </main>
  );
}
