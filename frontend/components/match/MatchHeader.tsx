"use client";

import { useEffect, useState, type ReactNode } from "react";
import { API_BASE, authHeaders } from "@/lib/api";
import { getAccessToken } from "@/lib/tokenStore";
import { MatchCardLive } from "@/components/match/MatchCardLive";

type Row = {
  id: string;
  matched_user_id?: string | null;
  for_user_id?: string;
  intro_accepted_at?: string | null;
  intro_passed_at?: string | null;
};

/**
 * The top of a company or investor page. With a match (Kevin's pick, or an
 * intro they asked you for), the match card takes the place of the plain
 * header; otherwise the page's own header shows.
 */
export function MatchHeader({ otherUserId, children, onFound }: { otherUserId: string; children: ReactNode; onFound?: (found: boolean) => void }) {
  const [token, setToken] = useState<string | null>(null);
  const [matchId, setMatchId] = useState<string | null | undefined>(undefined);

  useEffect(() => setToken(getAccessToken()), []);

  useEffect(() => {
    if (!token) return;
    const get = (path: string) =>
      fetch(`${API_BASE}${path}`, { headers: authHeaders(token) })
        .then((r) => (r.ok ? (r.json() as Promise<Row[]>) : []))
        .catch(() => [] as Row[]);
    void Promise.all([get("/kevin-matches"), get("/kevin-matches/received-intros")]).then(([mine, asked]) => {
      // A request waiting for your answer comes first, then Kevin's pick.
      const waiting = asked.find((r) => r.for_user_id === otherUserId && !r.intro_accepted_at && !r.intro_passed_at);
      const pick = mine.find((r) => r.matched_user_id === otherUserId);
      const answered = asked.find((r) => r.for_user_id === otherUserId);
      const id = (waiting ?? pick ?? answered)?.id ?? null;
      setMatchId(id);
      onFound?.(Boolean(id));
    });
  }, [token, otherUserId, onFound]);

  if (token && matchId) {
    return (
      <div className="rounded-[var(--radius)] border border-metatron-accent/35 bg-[var(--bg-card)] p-6 shadow-[var(--card-shadow)] md:p-7">
        <MatchCardLive matchId={matchId} token={token} layout="web" showProfile={false} />
      </div>
    );
  }
  // Until we know, the page's own header shows (most pages have no match).
  return <>{children}</>;
}
