"use client";

import { LogoImg } from "@/components/LogoImg";
import Link from "next/link";
import { useCallback, useEffect, useState } from "react";
import { API_BASE, authHeaders, authJsonHeaders } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { chequeRange } from "@/lib/utils";
import { COUNTRIES } from "@/lib/countries";
import { MatchHeader } from "@/components/match/MatchHeader";
import { stageName } from "@/components/browse/BrowseViews";
import { InvestorScoreChip, type InvestorScore } from "@/components/investor/InvestorScore";
import MetatronLoader from "@/components/MetatronLoader";

type Profile = {
  user_id: string;
  firm_name: string | null;
  bio: string | null;
  investment_thesis: string | null;
  sectors: string[] | null;
  stages: string[] | null;
  ticket_size_min: number | null;
  ticket_size_max: number | null;
  country: string | null;
  website: string | null;
  logo_url: string | null;
  team_members?: { name: string; role: string; linkedin: string }[];
};
type Summary = {
  review_count: number;
  avg_stars: number | null;
  pct_responded_fast: number | null;
  pct_useful_feedback: number | null;
  pct_founder_friendly: number | null;
  pct_would_pitch_again: number | null;
};
type Review = {
  id: string;
  overall_stars: number;
  responded_fast: boolean;
  useful_feedback: boolean;
  founder_friendly: boolean;
  would_pitch_again: boolean;
  comment: string | null;
  created_at: string;
  reviewer_label: string;
  is_mine: boolean;
  show_name: boolean;
};
type LinkedIn = {
  person_name: string | null;
  headline: string | null;
  career: string[];
  firm_industry: string | null;
  firm_size: string | null;
  firm_founded: number | null;
  firm_hq: string | null;
  person_url: string | null;
  company_url: string | null;
};
type Detail = {
  profile: Profile;
  summary: Summary;
  reviews: Review[];
  can_review: boolean;
  fit_score: number | null;
  investor_score?: InvestorScore | null;
  linkedin?: LinkedIn | null;
  named_label?: string | null;
  hidden_label?: string | null;
};

const href = (u: string) => (u.startsWith("http") ? u : `https://${u}`);

const TAGS = [
  ["responded_fast", "Responded fast", "pct_responded_fast"],
  ["useful_feedback", "Gave useful feedback", "pct_useful_feedback"],
  ["founder_friendly", "Founder-friendly terms", "pct_founder_friendly"],
  ["would_pitch_again", "Would pitch again", "pct_would_pitch_again"],
] as const;
type TagKey = (typeof TAGS)[number][0];

const card = "rounded-[var(--radius)] border border-[var(--border)] bg-[var(--bg-card)] shadow-[var(--card-shadow)]";

function initials(s: string): string {
  return (
    s
      .replace(/[^A-Za-z ]/g, " ")
      .split(/\s+/)
      .filter(Boolean)
      .slice(0, 2)
      .map((w) => w[0]!.toUpperCase())
      .join("") || "·"
  );
}

function Stars({ n }: { n: number }) {
  const full = Math.max(0, Math.min(5, Math.round(n)));
  return (
    <span aria-label={`${full} out of 5`} className="tracking-[1px] text-[var(--star)]">
      {"★".repeat(full)}
      <span className="text-[var(--overlay-12)]">{"★".repeat(5 - full)}</span>
    </span>
  );
}

/**
 * Investor profile as founders (and connectors) see it: thesis and focus,
 * founder rating with what founders say, and — for founders who've connected
 * with this investor — the review form.
 */
export function InvestorDetailView({ investorId, backHref }: { investorId: string; backHref: string }) {
  const { token, loading } = useAuth();
  const [data, setData] = useState<Detail | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [stars, setStars] = useState(0);
  const [tags, setTags] = useState<Record<TagKey, boolean>>({ responded_fast: false, useful_feedback: false, founder_friendly: false, would_pitch_again: false });
  const [comment, setComment] = useState("");
  const [formMsg, setFormMsg] = useState<{ ok: boolean; text: string } | null>(null);
  const [busy, setBusy] = useState(false);
  const [role, setRole] = useState<string | null>(null);
  const [showName, setShowName] = useState(true);
  const [editing, setEditing] = useState(false);

  const load = useCallback(async () => {
    if (!token) return;
    try {
      const [res, me] = await Promise.all([
        fetch(`${API_BASE}/investor-profile/public/${investorId}`, { headers: authHeaders(token) }),
        fetch(`${API_BASE}/auth/me`, { headers: authHeaders(token) }),
      ]);
      if (me.ok) setRole(((await me.json()) as { role: string }).role);
      if (!res.ok) {
        setError(res.status === 404 ? "This investor doesn't exist or has been removed." : "Couldn't load this investor.");
        return;
      }
      const d = (await res.json()) as Detail;
      setData(d);
      const mine = d.reviews.find((r) => r.is_mine);
      if (mine) {
        setStars(mine.overall_stars);
        setTags({ responded_fast: mine.responded_fast, useful_feedback: mine.useful_feedback, founder_friendly: mine.founder_friendly, would_pitch_again: mine.would_pitch_again });
        setComment(mine.comment ?? "");
        setShowName(mine.show_name);
      }
    } catch {
      setError("Couldn't load this investor.");
    }
  }, [token, investorId]);

  useEffect(() => {
    void load();
  }, [load]);

  async function postReview() {
    if (!token) return;
    if (!stars) {
      setFormMsg({ ok: false, text: "Pick a star rating first." });
      return;
    }
    setBusy(true);
    setFormMsg(null);
    try {
      const res = await fetch(`${API_BASE}/investor-profile/public/${investorId}/review`, {
        method: "POST",
        headers: authJsonHeaders(token),
        body: JSON.stringify({ overall_stars: stars, ...tags, comment, show_name: showName }),
      });
      if (!res.ok) {
        setFormMsg({ ok: false, text: (await res.text()) || "Couldn't post your review. Try again." });
        return;
      }
      setData((await res.json()) as Detail);
      setEditing(false);
      setFormMsg(null);
    } finally {
      setBusy(false);
    }
  }

  if (loading || !token) return null;
  const mine = data?.reviews.find((r) => r.is_mine);

  return (
    <main className="min-w-0 flex-1">
      <section className="mx-auto flex max-w-5xl flex-col gap-6 p-6 md:p-10">
        <Link href={backHref} className="text-sm text-metatron-accent hover:underline">
          ← Browse Investors
        </Link>

        {error && <p className="text-sm text-[var(--text-muted)]">{error}</p>}
        {!data && !error && <MetatronLoader compact />}

        {data && (
          <>
            {(() => {
              const p = data.profile;
              const name = p.firm_name || "Independent investor";
              return (
                <MatchHeader otherUserId={investorId}>
                <div className={`${card} flex flex-col gap-4 p-6`}>
                  {/* Top row: logo and name on the left, fit and score on the right. */}
                  <div className="flex flex-wrap items-center gap-4">
                    {p.logo_url ? (
                      <LogoImg src={p.logo_url} wideHeight={64} alt={`${name} logo`} className="h-16 w-16 shrink-0 rounded-2xl border border-[var(--border)] object-contain" />
                    ) : (
                      <span aria-hidden className="flex h-16 w-16 shrink-0 items-center justify-center rounded-2xl bg-metatron-accent/15 text-xl font-semibold text-metatron-accent">
                        {initials(name)}
                      </span>
                    )}
                    <h1 className="min-w-0 flex-1 text-[26px] font-semibold tracking-tight">{name}</h1>
                    <div className="flex flex-wrap items-center gap-2.5">
                      {data.fit_score != null && (
                        <span className="rounded-lg bg-[var(--good-bg)] px-3 py-2 font-mono text-[13px] text-[var(--good)]">{data.fit_score}% fit</span>
                      )}
                      <InvestorScoreChip score={data.investor_score} />
                    </div>
                  </div>
                  {(p.investment_thesis || p.bio) && <p className="text-[15px] leading-relaxed text-[var(--text-muted)]">{p.investment_thesis || p.bio}</p>}
                </div>
                </MatchHeader>
              );
            })()}

            <InvestorFacts profile={data.profile} linkedin={data.linkedin ?? null} />

            {(data.profile.team_members?.length ?? 0) > 0 && (
              <section className={`${card} flex flex-col gap-3 p-5`}>
                <span className="font-mono text-[11px] uppercase tracking-[0.14em] text-[var(--text-muted)]">Investment team</span>
                <div className="grid gap-3 [grid-template-columns:repeat(auto-fill,minmax(min(100%,220px),1fr))]">
                  {data.profile.team_members!.map((m, i) => (
                    <div key={i} className="flex items-center gap-3 rounded-[10px] bg-[var(--overlay-3)] p-3">
                      <span aria-hidden className="flex h-10 w-10 shrink-0 items-center justify-center rounded-full bg-metatron-accent/20 text-sm font-semibold text-[var(--accent-fg)]">
                        {initials(m.name)}
                      </span>
                      <div className="flex min-w-0 flex-1 flex-col">
                        <span className="truncate text-sm font-semibold">{m.name}</span>
                        <span className="truncate text-[13px] text-[var(--text-muted)]">{m.role || "—"}</span>
                      </div>
                      {m.linkedin && (
                        <a href={m.linkedin.startsWith("http") ? m.linkedin : `https://${m.linkedin}`} target="_blank" rel="noreferrer" className="text-xs text-[var(--accent-fg)] hover:underline">
                          LinkedIn
                        </a>
                      )}
                    </div>
                  ))}
                </div>
              </section>
            )}

            <div className="grid grid-cols-1 items-start gap-4 lg:grid-cols-2">
              <section className={`${card} flex flex-col gap-4 p-5`}>
                <span className="font-mono text-[11px] uppercase tracking-[0.14em] text-[var(--text-muted)]">Founder rating</span>
                {data.summary.review_count > 0 && data.summary.avg_stars != null ? (
                  <>
                    <div className="flex items-baseline gap-2.5">
                      <span className="text-[34px] font-semibold">{data.summary.avg_stars.toFixed(1)}</span>
                      <Stars n={data.summary.avg_stars} />
                    </div>
                    <span className="text-[13px] text-[var(--text-muted)]">
                      From {data.summary.review_count} founder{data.summary.review_count === 1 ? "" : "s"} who connected with them on metatron
                    </span>
                    {TAGS.map(([, label, pct]) => {
                      const v = Math.round(data.summary[pct] ?? 0);
                      return (
                        <div key={label} className="flex flex-col gap-1.5">
                          <div className="flex justify-between text-[13px]">
                            <span>{label}</span>
                            <span className="text-[var(--text-muted)]">{v}%</span>
                          </div>
                          <div className="h-1.5 overflow-hidden rounded bg-[var(--overlay-8)]">
                            <div className="h-full rounded bg-metatron-accent" style={{ width: `${v}%` }} />
                          </div>
                        </div>
                      );
                    })}
                  </>
                ) : (
                  <p className="text-sm text-[var(--text-muted)]">No founder has reviewed this investor yet. Founders who connect with them can leave the first review.</p>
                )}
              </section>

              {data.can_review && mine && !editing ? (
                <section className={`${card} flex flex-col gap-3 p-5`}>
                  <div className="flex items-center justify-between gap-3">
                    <h2 className="text-base font-semibold">Your review</h2>
                    <button
                      type="button"
                      onClick={() => setEditing(true)}
                      className="min-h-9 rounded-lg border border-[var(--overlay-12)] px-3.5 text-[13px] font-medium hover:bg-[var(--overlay-4)]"
                    >
                      Edit
                    </button>
                  </div>
                  <Stars n={mine.overall_stars} />
                  {TAGS.some(([k]) => mine[k]) && (
                    <div className="flex flex-wrap gap-1.5">
                      {TAGS.filter(([k]) => mine[k]).map(([k, label]) => (
                        <span key={k} className="rounded-full bg-[var(--overlay-6)] px-2.5 py-0.5 text-xs text-[var(--text-muted)]">
                          {label}
                        </span>
                      ))}
                    </div>
                  )}
                  {mine.comment && <p className="text-sm text-[var(--text-muted)]">{mine.comment}</p>}
                  <span className="text-xs text-[var(--text-muted)]">Shown as {mine.reviewer_label}</span>
                </section>
              ) : data.can_review ? (
                <section className={`${card} flex flex-col gap-4 border-metatron-accent/40 p-5`}>
                  <h2 className="text-base font-semibold">{mine ? "Edit your review" : `Review ${data.profile.firm_name || "this investor"}`}</h2>
                  <fieldset className="flex flex-col gap-1.5">
                    <legend className="mb-1.5 text-[13px] font-semibold">Overall</legend>
                    <div className="flex gap-1">
                      {[1, 2, 3, 4, 5].map((n) => (
                        <button
                          key={n}
                          type="button"
                          aria-label={`${n} star${n > 1 ? "s" : ""}`}
                          aria-pressed={stars === n}
                          onClick={() => setStars(n)}
                          className={`h-10 w-10 rounded-[10px] border border-[var(--overlay-12)] text-lg ${stars >= n ? "text-[var(--star)]" : "text-[var(--overlay-12)]"}`}
                        >
                          ★
                        </button>
                      ))}
                    </div>
                  </fieldset>
                  <div className="flex flex-wrap gap-2">
                    {TAGS.map(([key, label]) => (
                      <button
                        key={key}
                        type="button"
                        aria-pressed={tags[key]}
                        onClick={() => setTags({ ...tags, [key]: !tags[key] })}
                        className={`min-h-8 rounded-full px-3 text-[13px] ${tags[key] ? "bg-metatron-accent/15 text-[var(--text)]" : "bg-[var(--overlay-6)] text-[var(--text-muted)]"}`}
                      >
                        {label}
                      </button>
                    ))}
                  </div>
                  <label className="flex flex-col gap-1.5 text-[13px] font-semibold">
                    <span>
                      What was it like? <span className="font-normal text-[var(--text-muted)]">(optional)</span>
                    </span>
                    <textarea
                      rows={3}
                      maxLength={1000}
                      value={comment}
                      onChange={(e) => setComment(e.target.value)}
                      placeholder="How did the conversation go?"
                      className="w-full resize-y rounded-[10px] border border-[var(--overlay-12)] bg-[var(--bg)] px-3.5 py-2.5 text-sm font-normal text-[var(--text)] outline-none focus:border-metatron-accent"
                    />
                  </label>
                  {data.named_label && data.hidden_label && data.named_label !== data.hidden_label && (
                    <fieldset className="flex flex-col gap-1.5 text-sm">
                      <legend className="mb-1 text-[13px] font-semibold">Show as</legend>
                      <label className="flex items-center gap-2">
                        <input type="radio" name="investor-review-show-name" checked={showName} onChange={() => setShowName(true)} className="accent-[var(--accent)]" />
                        {data.named_label}
                      </label>
                      <label className="flex items-center gap-2">
                        <input type="radio" name="investor-review-show-name" checked={!showName} onChange={() => setShowName(false)} className="accent-[var(--accent)]" />
                        {data.hidden_label}
                      </label>
                    </fieldset>
                  )}
                  {formMsg && <p className={`text-[13px] ${formMsg.ok ? "text-metatron-accent" : "text-[var(--danger)]"}`}>{formMsg.text}</p>}
                  <div className="flex gap-2">
                    {mine && (
                      <button
                        type="button"
                        onClick={() => setEditing(false)}
                        className="inline-flex min-h-11 items-center rounded-xl border border-[var(--overlay-12)] px-5 text-sm font-medium hover:bg-[var(--overlay-4)]"
                      >
                        Cancel
                      </button>
                    )}
                    <button
                      type="button"
                      disabled={busy}
                      onClick={() => void postReview()}
                      className="inline-flex min-h-11 items-center rounded-xl bg-metatron-accent px-5 text-sm font-semibold text-white hover:bg-metatron-accent-hover disabled:opacity-60"
                    >
                      {mine ? "Save" : "Post review"}
                    </button>
                  </div>
                </section>
              ) : (
                <section className={`${card} flex flex-col gap-2 p-5`}>
                  <h2 className="text-base font-semibold">Reviews come from founders</h2>
                  <p className="text-sm text-[var(--text-muted)]">
                    {role === "STARTUP"
                      ? "You can review this investor once you've connected with them."
                      : "Only founders who have connected with an investor can review them."}
                  </p>
                </section>
              )}
            </div>

            <section className="flex flex-col gap-2.5">
              <h2 className="text-lg font-semibold">What founders say</h2>
              {data.reviews.length === 0 ? (
                <p className="text-sm text-[var(--text-muted)]">No reviews yet.</p>
              ) : (
                data.reviews.map((r) => (
                  <article key={r.id} className={`${card} flex flex-col gap-2 p-4`}>
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <span className="text-sm font-semibold">
                        {r.reviewer_label}
                        {r.is_mine ? " (you)" : ""}
                      </span>
                      <Stars n={r.overall_stars} />
                    </div>
                    {(r.responded_fast || r.useful_feedback || r.founder_friendly || r.would_pitch_again) && (
                      <div className="flex flex-wrap gap-1.5">
                        {TAGS.filter(([k]) => r[k]).map(([k, label]) => (
                          <span key={k} className="rounded-full bg-[var(--overlay-6)] px-2.5 py-0.5 text-xs text-[var(--text-muted)]">
                            {label}
                          </span>
                        ))}
                      </div>
                    )}
                    {r.comment && <p className="text-sm text-[var(--text-muted)]">{r.comment}</p>}
                  </article>
                ))
              )}
            </section>
          </>
        )}
      </section>
    </main>
  );
}

function Fact({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <div className="flex flex-col gap-1.5 sm:flex-row sm:gap-4">
      <span className="w-28 shrink-0 text-[13px] text-[var(--text-muted)]">{label}</span>
      <div className="min-w-0 flex-1 text-sm">{children}</div>
    </div>
  );
}

function Chips({ list }: { list: string[] }) {
  return (
    <div className="flex flex-wrap gap-1.5">
      {list.map((c) => (
        <span key={c} className="rounded-full bg-[var(--overlay-6)] px-2.5 py-0.5 text-xs text-[var(--text-muted)]">
          {c}
        </span>
      ))}
    </div>
  );
}

/** What a founder wants to know before reaching out: focus, cheque, and who they are on LinkedIn. */
function InvestorFacts({ profile: p, linkedin: li }: { profile: Profile; linkedin: LinkedIn | null }) {
  const cheque = chequeRange(p.ticket_size_min, p.ticket_size_max);
  const firm = [li?.firm_industry, li?.firm_size, li?.firm_founded ? `Founded ${li.firm_founded}` : null, li?.firm_hq].filter(Boolean) as string[];
  const links = [
    p.website ? { label: "Website", url: p.website } : null,
    li?.company_url ? { label: "Firm LinkedIn", url: li.company_url } : null,
    li?.person_url ? { label: li.person_name ? `${li.person_name} on LinkedIn` : "LinkedIn", url: li.person_url } : null,
  ].filter(Boolean) as { label: string; url: string }[];
  const any = (p.sectors?.length ?? 0) > 0 || (p.stages?.length ?? 0) > 0 || cheque || p.country || firm.length > 0 || li?.headline || (li?.career.length ?? 0) > 0 || links.length > 0;
  if (!any) return null;
  return (
    <section className={`${card} flex flex-col gap-3.5 p-5`}>
      <span className="font-mono text-[11px] uppercase tracking-[0.14em] text-[var(--text-muted)]">Details</span>
      {(p.sectors?.length ?? 0) > 0 && (
        <Fact label="Sectors">
          <Chips list={p.sectors!} />
        </Fact>
      )}
      {(p.stages?.length ?? 0) > 0 && (
        <Fact label="Stages">
          <Chips list={p.stages!.map(stageName)} />
        </Fact>
      )}
      {cheque && <Fact label="Cheque size">{cheque}</Fact>}
      {p.country && <Fact label="Based in">{COUNTRIES.find((x) => x.code === p.country!.toUpperCase())?.name ?? p.country}</Fact>}
      {firm.length > 0 && <Fact label="Firm">{firm.join(" · ")}</Fact>}
      {li?.headline && <Fact label={li.person_name ?? "Partner"}>{li.headline}</Fact>}
      {(li?.career.length ?? 0) > 0 && (
        <Fact label="Before">
          <ul className="flex flex-col gap-0.5">
            {li!.career.map((c) => (
              <li key={c}>{c}</li>
            ))}
          </ul>
        </Fact>
      )}
      {links.length > 0 && (
        <Fact label="Links">
          <div className="flex flex-wrap gap-x-4 gap-y-1">
            {links.map((l) => (
              <a key={l.label} href={href(l.url)} target="_blank" rel="noreferrer" className="text-[var(--accent-fg)] hover:underline">
                {l.label}
              </a>
            ))}
          </div>
        </Fact>
      )}
    </section>
  );
}
