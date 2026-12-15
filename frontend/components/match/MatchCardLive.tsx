"use client";

import { useEffect, useState } from "react";
import { API_BASE, authHeaders, authJsonHeaders } from "@/lib/api";
import { MatchCard, type MatchData } from "@/components/match/MatchCard";
import MetatronLoader from "@/components/MetatronLoader";

/** The match card for the signed-in user, loaded by match id. */
export function MatchCardLive({
  matchId,
  token,
  onChange,
  layout = "web",
  showProfile = true,
}: {
  layout?: "web" | "phone";
  showProfile?: boolean;
  matchId: string;
  token: string;
  /** Called after an action, with the new status. */
  onChange?: (status: MatchData["status"]) => void;
}) {
  const [data, setData] = useState<MatchData | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    setData(null);
    setError(null);
    fetch(`${API_BASE}/match-page/${matchId}/me`, { headers: authHeaders(token) })
      .then(async (r) => (r.ok ? setData((await r.json()) as MatchData) : setError((await r.text()) || "Couldn't load this match.")))
      .catch(() => setError("Couldn't load this match."));
  }, [matchId, token]);

  if (error) return <p className="text-sm text-[var(--text-muted)]">{error}</p>;
  if (!data) return <MetatronLoader />;

  return (
    <MatchCard
      key={matchId}
      data={data}
      layout={layout}
      showProfile={showProfile}
      onDeckOpen={() => {
        // Feeds the founder's deck activity; the intro path also sends their one-time email.
        const url =
          data.side === "recipient" ? `${API_BASE}/kevin-matches/${matchId}/view-deck` : data.other_user_id ? `${API_BASE}/deck-views/${data.other_user_id}` : null;
        if (url) void fetch(url, { method: "POST", headers: authJsonHeaders(token), keepalive: true }).catch(() => {});
      }}
      onAct={async (action, reason) => {
        const r = await fetch(`${API_BASE}/match-page/${matchId}/me/act`, {
          method: "POST",
          headers: authJsonHeaders(token),
          body: JSON.stringify({ action, reason: reason ?? null }),
        }).catch(() => null);
        if (!r?.ok) throw new Error((await r?.text()) || "That didn't work. Please try again.");
        const { status } = (await r.json()) as { status: MatchData["status"] };
        onChange?.(status);
        return status;
      }}
    />
  );
}
