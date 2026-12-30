"use client";

import Link from "next/link";
import { useCallback, useEffect, useState } from "react";
import { API_BASE, authJsonHeaders } from "@/lib/api";
import { useUpgrade } from "@/components/upgrade/UpgradeProvider";
import AngelRatingCard, { type AngelRating } from "@/components/startup/AngelRating";
import { ScoreBar, card, eyebrow } from "@/components/startup/dashboardStyles";

type AngelScore = {
  score: number;
  team_score: number | null;
  market_score: number | null;
  traction_score: number | null;
  pitch_score: number | null;
  reasoning: string | null;
  generated_at: string;
  /** False once the profile, pitch or deck changed after this score. */
  up_to_date: boolean;
};

const PARTS = [
  { k: "team_score", label: "Team" },
  { k: "market_score", label: "Market" },
  { k: "traction_score", label: "Traction" },
  { k: "pitch_score", label: "Pitch" },
] as const;

/** Angel Score, top of the dashboard's right-hand column. Free accounts get the
 * number only; the backend leaves the breakdown out for them. Kevin re-scores
 * (an AI call) only when there's no score yet or the pitch changed since. */
export default function AngelScoreCard({ token }: { token: string }) {
  const { openUpgrade } = useUpgrade();
  const [score, setScore] = useState<AngelScore | null>(null);
  const [rating, setRating] = useState<AngelRating | null>(null);
  const [loading, setLoading] = useState(true);
  const [refreshing, setRefreshing] = useState(false);
  const [showReasoning, setShowReasoning] = useState(false);

  const load = useCallback(async (): Promise<AngelScore | null> => {
    const res = await fetch(`${API_BASE}/angel-score`, { headers: authJsonHeaders(token) });
    const s = res.ok ? ((await res.json()) as AngelScore | null) : null;
    setScore(s);
    setLoading(false);
    return s;
  }, [token]);

  const generate = useCallback(async () => {
    setRefreshing(true);
    try {
      const res = await fetch(`${API_BASE}/angel-score`, {
        method: "POST",
        headers: authJsonHeaders(token),
      });
      if (res.ok) setScore((await res.json()) as AngelScore);
    } finally {
      setRefreshing(false);
    }
  }, [token]);

  useEffect(() => {
    void (async () => {
      const res = await fetch(`${API_BASE}/angel-score/rating`, { headers: authJsonHeaders(token) }).catch(() => null);
      const saved = res?.ok ? ((await res.json()) as AngelRating | null) : null;
      if (saved) return setRating(saved);
      const s = await load();
      if (!s || !s.up_to_date) void generate();
    })();
  }, [token, load, generate]);

  if (rating) return <AngelRatingCard rating={rating} />;

  const parts = PARTS.map((p) => ({ ...p, value: score ? score[p.k] : null }));
  const hasBreakdown = parts.some((p) => p.value != null);
  const scored = parts.filter((p) => p.value != null);
  const weakest = scored.length ? scored.reduce((a, b) => ((b.value ?? 0) < (a.value ?? 0) ? b : a)) : null;

  return (
    <section className={`${card} p-[22px]`}>
      <div className="flex items-center justify-between gap-2">
        <span className={`${eyebrow} text-[var(--text-muted)]`}>Angel Score</span>
        {score && (
          <span className="text-xs text-[var(--text-muted)]">
            {refreshing ? "Updating…" : `Updated ${new Date(score.generated_at).toLocaleDateString()}`}
          </span>
        )}
      </div>

      <div className="flex items-baseline gap-1">
        <span className={`mono-num text-5xl font-semibold ${score ? "text-[var(--text)]" : "text-[var(--text-muted)]"}`}>
          {loading ? "…" : (score?.score ?? "—")}
        </span>
        <span className="text-[var(--text-muted)]">/100</span>
      </div>

      {!loading && !score ? (
        <p className="text-sm leading-relaxed text-[var(--text-muted)]">
          Your investor-readiness rating. Kevin scores you once your pitch is in.
        </p>
      ) : hasBreakdown ? (
        <>
          <div className="flex flex-col gap-2">
            {parts.map((p) => (
              <ScoreBar key={p.k} label={p.label} value={p.value} max={25} tone={weakest && p.k === weakest.k ? "warn" : "accent"} />
            ))}
          </div>
          {weakest && (
            <p className="text-[13px] leading-relaxed text-[var(--text-muted)]">
              {weakest.label} is holding you back.{" "}
              <Link href="/startup/profile" className="-my-3 inline-block py-3 text-[var(--accent-fg)] hover:underline">
                Improve it
              </Link>
            </p>
          )}
          {score?.reasoning && (
            <div className="flex flex-col items-start gap-1">
              <p className={`text-xs leading-relaxed text-[var(--text-muted)] ${showReasoning ? "" : "line-clamp-3"}`}>{score.reasoning}</p>
              {score.reasoning.length > 140 && (
                <button
                  type="button"
                  onClick={() => setShowReasoning((v) => !v)}
                  className="-my-2 py-2 text-xs font-medium text-[var(--accent-fg)] hover:underline"
                >
                  {showReasoning ? "Less" : "More"}
                </button>
              )}
            </div>
          )}
        </>
      ) : score ? (
        <p className="flex items-start gap-2 text-[13px] leading-relaxed text-[var(--text-muted)]">
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" aria-hidden="true" className="mt-0.5 shrink-0">
            <rect x="4" y="11" width="16" height="10" rx="2" />
            <path d="M8 11V7a4 4 0 0 1 8 0v4" />
          </svg>
          <span>
            Team, Market, Traction and Pitch breakdown on Basic and Pro.{" "}
            <button type="button" onClick={openUpgrade} className="text-[var(--accent-fg)] hover:underline">
              Upgrade
            </button>
          </span>
        </p>
      ) : null}
    </section>
  );
}
