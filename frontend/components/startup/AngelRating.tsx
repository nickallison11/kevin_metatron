"use client";

import Link from "next/link";
import { useUpgrade } from "@/components/upgrade/UpgradeProvider";
import { card, eyebrow } from "@/components/startup/dashboardStyles";

/** The 15-question Angel Score (GET /angel-score). */
export type AngelRating = {
  /** Null with too few answers. */
  score: number | null;
  answered: number;
  needed: number;
  questions: number;
  /** Empty on Free, and without a score. */
  areas: { label: string; points: number; of: number }[];
  /** Unanswered questions and the pitch section where each belongs. */
  missing: { label: string; section: string }[];
  generated_at: string;
};

export default function AngelRatingCard({ rating, updating = false }: { rating: AngelRating; updating?: boolean }) {
  const { openUpgrade } = useUpgrade();
  const { score, areas, missing } = rating;
  return (
    <section className={`${card} p-[22px]`}>
      <div className="flex items-center justify-between gap-2">
        <span className={`${eyebrow} text-[var(--text-muted)]`}>Angel Score</span>
        <span className="text-xs text-[var(--text-muted)]">
          {updating ? "Updating…" : `Updated ${new Date(rating.generated_at).toLocaleDateString()}`}
        </span>
      </div>

      <div className="flex items-baseline gap-1">
        <span className={`mono-num text-5xl font-semibold ${score != null ? "text-[var(--text)]" : "text-[var(--text-muted)]"}`}>{score ?? "—"}</span>
        <span className="text-[var(--text-muted)]">/100</span>
      </div>
      <p className="text-[13px] leading-relaxed text-[var(--text-muted)]">
        {score != null
          ? "Based on what you told Kevin."
          : `Not enough answers yet: ${rating.answered} of ${rating.questions}. Your score starts at ${rating.needed}.`}
      </p>

      {areas.length > 0 && (
        <div className="flex flex-col gap-2">
          {areas.map((a) => (
            <div key={a.label} className="flex items-center gap-2.5">
              <span className="w-[76px] shrink-0 font-mono text-[10px] uppercase tracking-wide text-[var(--text-muted)]">{a.label}</span>
              <div aria-hidden className="h-1.5 flex-1 overflow-hidden rounded-full bg-[var(--overlay-8)]">
                <div className="h-1.5 rounded-full bg-metatron-accent" style={{ width: `${(a.points / a.of) * 100}%` }} />
              </div>
              <span className="mono-num w-12 text-right text-xs text-[var(--text)]">
                {a.points}
                <span className="text-[var(--text-muted)]">/{a.of}</span>
              </span>
            </div>
          ))}
        </div>
      )}
      {score != null && areas.length === 0 && (
        <p className="text-[13px] leading-relaxed text-[var(--text-muted)]">
          Points per area on Basic and Pro.{" "}
          <button type="button" onClick={openUpgrade} className="text-[var(--accent-fg)] hover:underline">
            Upgrade
          </button>
        </p>
      )}

      {missing.length > 0 && (
        <div className="flex flex-col gap-2">
          <span className="text-[13px] text-[var(--text-muted)]">Missing answers</span>
          <div className="flex flex-wrap gap-1.5">
            {missing.map((m) => (
              <Link
                key={m.label}
                href={`/startup/profile?edit=${m.section}`}
                className="inline-flex min-h-8 items-center rounded-full border border-[var(--border)] px-3 text-xs text-[var(--warn)] hover:bg-[var(--overlay-4)]"
              >
                {m.label}
              </Link>
            ))}
          </div>
        </div>
      )}
    </section>
  );
}
