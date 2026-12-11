// Investor Score: how complete an investor's profile is (0–100, fixed points
// per field, worked out by the backend). `parts` is missing when the viewer's
// plan shows the number only (founders on Free).

export type InvestorScorePart = { id: string; label: string; points: number; done: boolean };
export type InvestorScore = { score: number; parts?: InvestorScorePart[] | null };

/** Small chip for cards and lists. */
export function InvestorScoreChip({ score }: { score?: InvestorScore | null }) {
  if (!score) return null;
  return (
    <span
      className="inline-flex items-center gap-1 rounded-full bg-[var(--overlay-6)] px-2 py-0.5 font-mono text-[11px] text-[var(--text-muted)]"
      title="Investor Score: how complete this investor's profile is"
    >
      Investor Score <strong className="font-semibold text-[var(--text)]">{score.score}</strong>
    </span>
  );
}

/** Score bar plus what is done / missing. `own` words the missing items as things to add. */
export function InvestorScoreBreakdown({ score, own = false }: { score: InvestorScore; own?: boolean }) {
  const parts = score.parts ?? [];
  const missing = parts.filter((p) => !p.done);
  return (
    <div className="flex flex-col gap-3">
      <div className="h-1.5 overflow-hidden rounded bg-[var(--overlay-8)]" role="img" aria-label={`Investor Score ${score.score} of 100`}>
        <i className="block h-full rounded bg-metatron-accent" style={{ width: `${Math.min(100, Math.max(0, score.score))}%` }} />
      </div>
      {parts.length > 0 && (
        <ul className="flex flex-wrap gap-2">
          {(own ? missing : parts).map((p) => (
            <li
              key={p.id}
              className={`rounded-full px-2.5 py-1 text-[12px] ${
                p.done ? "bg-metatron-accent/15 text-[var(--accent-fg)]" : "bg-[var(--overlay-6)] text-[var(--text-muted)]"
              }`}
            >
              {p.done ? "✓ " : `+${p.points} `}
              {p.label}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
