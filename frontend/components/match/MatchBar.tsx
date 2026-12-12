"use client";

import { useEffect, useState } from "react";
import { API_BASE, authHeaders } from "@/lib/api";
import { getAccessToken } from "@/lib/tokenStore";
import { MatchDialog } from "@/components/match/MatchDialog";

type Found = { id: string; score: number; reasoning: string | null; status: string };

/**
 * On a profile page: when Kevin matched you with this person (or they asked
 * you for an intro), a bar that opens the one match card.
 */
export function MatchBar({ otherUserId, onFound }: { otherUserId: string; onFound?: (found: boolean) => void }) {
  const [token, setToken] = useState<string | null>(null);
  const [found, setFound] = useState<Found | null>(null);
  const [open, setOpen] = useState(false);

  useEffect(() => setToken(getAccessToken()), []);

  useEffect(() => {
    if (!token) return;
    const get = (path: string) =>
      fetch(`${API_BASE}${path}`, { headers: authHeaders(token) })
        .then((r) => (r.ok ? r.json() : []))
        .catch(() => []);
    void Promise.all([get("/kevin-matches"), get("/kevin-matches/received-intros")]).then(([mine, asked]) => {
      type Row = {
        id: string;
        score: number;
        reasoning: string | null;
        matched_user_id?: string | null;
        for_user_id?: string;
        intro_requested_at?: string | null;
        intro_accepted_at?: string | null;
        intro_passed_at?: string | null;
      };
      const status = (r: Row) =>
        r.intro_accepted_at ? "Connected" : r.intro_passed_at ? "Declined" : r.intro_requested_at ? "Intro requested" : "";
      const m = (mine as Row[]).find((r) => r.matched_user_id === otherUserId);
      const a = (asked as Row[]).find((r) => r.for_user_id === otherUserId);
      const hit = m ?? a;
      const res = hit ? { id: hit.id, score: hit.score, reasoning: hit.reasoning, status: a && !m ? (status(a) === "Intro requested" ? "Wants to connect" : status(a)) : status(hit) } : null;
      setFound(res);
      onFound?.(Boolean(res));
    });
  }, [token, otherUserId, onFound]);

  if (!token || !found) return null;
  return (
    <>
      <div className="flex flex-wrap items-center gap-3 rounded-[var(--radius)] border border-metatron-accent/40 bg-metatron-accent/[0.07] p-4">
        <span className="font-mono text-[11px] uppercase tracking-[0.14em] text-[var(--accent-fg)]">Kevin&apos;s match</span>
        <span className="rounded-lg bg-[var(--good-bg)] px-2 py-0.5 font-mono text-xs text-[var(--good)]">{found.score}% fit</span>
        {found.status && <span className="text-[13px] text-[var(--text-muted)]">{found.status}</span>}
        {found.reasoning && <span className="min-w-0 flex-[1_1_240px] truncate text-sm text-[var(--text-muted)]">{found.reasoning}</span>}
        <button
          type="button"
          onClick={() => setOpen(true)}
          className="ml-auto inline-flex min-h-10 items-center rounded-[10px] bg-metatron-accent px-4 text-[13px] font-semibold text-white hover:bg-metatron-accent-hover"
        >
          Open match
        </button>
      </div>
      <MatchDialog matchId={open ? found.id : null} token={token} onClose={() => setOpen(false)} />
    </>
  );
}
