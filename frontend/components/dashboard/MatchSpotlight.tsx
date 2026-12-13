"use client";

import Link from "next/link";
import { useCallback, useEffect, useMemo, useState } from "react";
import { API_BASE, authJsonHeaders } from "@/lib/api";
import { MatchCardLive } from "@/components/match/MatchCardLive";

type Pick = {
  id: string;
  generated_at: string;
  first_matched_at?: string | null;
  intro_requested_at?: string | null;
};

/**
 * Kevin's picks on the dashboard, one at a time, in the one match card.
 * A pick you ask an intro for, or pass on, stays on screen until you move on.
 */
export function MatchSpotlight({
  token,
  allHref,
  onIntroRequested,
  onCount,
  emptyText = "Kevin brings new matches every week.",
}: {
  token: string;
  allHref: string;
  onIntroRequested?: () => void;
  onCount?: (newThisWeek: number) => void;
  emptyText?: string;
}) {
  const [matches, setMatches] = useState<Pick[] | null>(null);
  const [done, setDone] = useState<string[]>([]);
  const [acted, setActed] = useState<string | null>(null);
  const [pos, setPos] = useState(0);

  const load = useCallback(async () => {
    const get = async (method: "GET" | "POST") => {
      const res = await fetch(`${API_BASE}/kevin-matches`, { method, headers: authJsonHeaders(token) }).catch(() => null);
      return res?.ok ? ((await res.json()) as Pick[]) : null;
    };
    const cached = await get("GET");
    if (cached && cached.length) setMatches(cached);
    const fresh = await get("POST");
    setMatches(fresh ?? cached ?? []);
  }, [token]);

  useEffect(() => {
    void load();
  }, [load]);

  useEffect(() => {
    if (!matches || !onCount) return;
    const weekAgo = Date.now() - 7 * 86400000;
    onCount(matches.filter((m) => new Date(m.first_matched_at ?? m.generated_at).getTime() >= weekAgo).length);
  }, [matches, onCount]);

  const list = useMemo(() => (matches ?? []).filter((m) => !m.intro_requested_at && !done.includes(m.id)), [matches, done]);

  if (matches === null) {
    return <section className="rounded-[18px] border border-[var(--border)] bg-[var(--bg-card)] p-8 text-sm text-[var(--text-muted)]">Kevin is finding your best matches…</section>;
  }
  if (list.length === 0) {
    return (
      <section className="flex flex-col gap-2 rounded-[18px] border border-[var(--border)] bg-[var(--bg-card)] p-8">
        <h2 className="text-lg font-semibold">No picks right now</h2>
        <p className="text-sm text-[var(--text-muted)]">{emptyText}</p>
      </section>
    );
  }

  const at = Math.min(pos, list.length - 1);
  const shown = list[at];

  function step(d: number) {
    if (acted) {
      // The one you acted on leaves; the next one slides into its place.
      const rest = list.length - 1;
      setDone((x) => [...x, acted]);
      setActed(null);
      setPos(rest === 0 ? 0 : d > 0 ? at % rest : (at - 1 + rest) % rest);
      return;
    }
    setPos((at + d + list.length) % list.length);
  }

  return (
    <section aria-labelledby="spotlight-title" className="overflow-hidden rounded-[18px] border border-[var(--border)] bg-[var(--bg-card)] shadow-[var(--card-shadow)]">
      <div className="flex items-center justify-between gap-3 border-b border-[var(--border)] px-6 py-4">
        <h2 id="spotlight-title" className="font-mono text-[11px] font-medium uppercase tracking-[0.14em] text-[var(--accent-fg)]">
          Kevin&apos;s pick {at + 1} of {list.length}
        </h2>
        <div className="flex items-center gap-2">
          <Link href={allHref} className="mr-2 text-[13px] text-[var(--accent-fg)] hover:underline">
            All matches
          </Link>
          <button type="button" aria-label="Previous match" onClick={() => step(-1)} className="flex h-10 w-10 items-center justify-center rounded-[10px] border border-[var(--overlay-12)] text-[var(--text)] hover:bg-[var(--overlay-4)]">
            <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" aria-hidden>
              <path d="M15 6l-6 6 6 6" />
            </svg>
          </button>
          <button type="button" aria-label="Next match" onClick={() => step(1)} className="flex h-10 w-10 items-center justify-center rounded-[10px] border border-[var(--overlay-12)] text-[var(--text)] hover:bg-[var(--overlay-4)]">
            <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" aria-hidden>
              <path d="M9 6l6 6-6 6" />
            </svg>
          </button>
        </div>
      </div>
      <div className="p-6 md:p-8">
        <MatchCardLive
          key={shown.id}
          matchId={shown.id}
          token={token}
          onChange={(status) => {
            setActed(shown.id);
            if (status === "requested") onIntroRequested?.();
          }}
        />
      </div>
    </section>
  );
}
