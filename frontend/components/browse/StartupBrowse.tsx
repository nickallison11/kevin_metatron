"use client";

import Link from "next/link";
import { useCallback, useEffect, useState } from "react";
import { API_BASE, authHeaders } from "@/lib/api";
import { getAccessToken } from "@/lib/tokenStore";
import { BrowseViews, matchKey, type BrowseItem } from "@/components/browse/BrowseViews";
import { MatchDialog } from "@/components/match/MatchDialog";
import type { StartupPublicSummary } from "@/components/StartupPublicCard";

/** One of Kevin's matches for this investor (GET /kevin-matches). */
type KevinMatch = {
  id: string;
  matched_user_id: string | null;
  score: number;
  reasoning: string | null;
  firm_name: string | null;
  one_liner: string | null;
  stage: string | null;
  sector: string | null;
  country: string | null;
  intro_requested_at: string | null;
  intro_accepted_at?: string | null;
  intro_passed_at?: string | null;
};

/** Browse Startups results with the Cards / List / Feed / By fit switch. */
export function StartupBrowse({
  startups,
  detailBase,
  kevinPicks = false,
}: {
  startups: StartupPublicSummary[];
  detailBase: string;
  /** Investors: also list startups Kevin found outside metatron. */
  kevinPicks?: boolean;
}) {
  const [token, setToken] = useState<string | null>(null);
  const [matches, setMatches] = useState<KevinMatch[]>([]);
  const [openMatch, setOpenMatch] = useState<string | null>(null);
  useEffect(() => setToken(getAccessToken()), []);

  const load = useCallback(async () => {
    if (!token || !kevinPicks) return;
    const get = () => fetch(`${API_BASE}/kevin-matches`, { headers: authHeaders(token) }).catch(() => null);
    const first = await get();
    if (first?.ok) setMatches((await first.json()) as KevinMatch[]);
    // Then ask Kevin to refresh them: cached unless out of date (6 hours on
    // paid plans, or after a profile change). A refresh also looks for new
    // startups outside metatron, so it can take a few seconds.
    const r = await fetch(`${API_BASE}/kevin-matches`, { method: "POST", headers: authHeaders(token) }).catch(() => null);
    if (r?.ok) setMatches((await r.json()) as KevinMatch[]);
  }, [token, kevinPicks]);
  useEffect(() => {
    void load();
  }, [load]);

  const items: BrowseItem[] = startups.map((s) => ({
    id: s.user_id,
    name: s.company_name || "Unnamed company",
    verified: s.verified,
    logoUrl: s.logo_url,
    place: [s.country, s.stage].filter(Boolean).join(" · ") || null,
    text: s.one_liner,
    chips: [s.sector, s.company_size?.replace(" employees", " staff"), s.founded ? `Founded ${s.founded}` : null, s.community_score != null ? `★ ${s.community_score.toFixed(1)} (${s.rating_count})` : null].filter(Boolean) as string[],
    score: s.angel_score != null ? `Angel Score ${s.angel_score}` : "Not scored yet",
    href: `${detailBase}/${s.user_id}`,
    facets: {
      stages: s.stage ? [s.stage] : [],
      sectors: (s.sector ?? "").split(",").map((x) => x.trim()).filter(Boolean),
      country: s.country,
      hasDeck: Boolean(s.pitch_deck_url),
    },
  }));

  // Startups Kevin found that aren't on metatron: no page, the match opens
  // in the popup. Listed only under "Your matches".
  const outside: BrowseItem[] = matches
    .filter((m) => !m.matched_user_id)
    .map((m) => ({
      id: matchKey(m),
      name: m.firm_name || "Startup",
      place: [m.country, m.stage].filter(Boolean).join(" · ") || null,
      text: m.one_liner?.trim() || null,
      chips: [m.sector, "Not on metatron"].filter(Boolean) as string[],
      onOpen: () => setOpenMatch(m.id),
      matchOnly: true,
      // LinkedIn's industry and country names differ from metatron's filter
      // values: searchable, kept out of the filters.
      searchText: [m.sector, m.country].filter(Boolean).join(" "),
    }));
  const byId = Object.fromEntries(matches.map((m) => [m.id, m]));

  return (
    <>
    <BrowseViews
      storageKey="startups"
      items={[...items, ...outside]}
      matchList={kevinPicks ? matches : undefined}
      token={token}
      kind="startups"
      searchPlaceholder="Search name, sector or country"
      emptyText="No startups match those filters."
      actions={(it) => {
        if (it.onOpen) {
          const m = byId[it.id.replace(/^match:/, "")];
          if (m?.intro_accepted_at) return <span className="text-[13px] font-medium text-[var(--good)]">Connected</span>;
          if (m?.intro_passed_at) return <span className="text-[13px] text-[var(--text-muted)]">Declined</span>;
          if (m?.intro_requested_at) return <span className="text-[13px] text-[var(--text-muted)]">Intro requested</span>;
          return (
            <button
              type="button"
              onClick={it.onOpen}
              className="min-h-10 whitespace-nowrap rounded-[10px] bg-metatron-accent px-3.5 text-[13px] font-semibold text-white hover:bg-metatron-accent-hover"
            >
              Introduce us
            </button>
          );
        }
        return (
          <Link
            href={it.href ?? "#"}
            className="inline-flex min-h-10 items-center rounded-[10px] bg-metatron-accent px-4 text-[13px] font-semibold text-white hover:bg-metatron-accent-hover"
          >
            View
          </Link>
        );
      }}
    />
    {token && (
      <MatchDialog matchId={openMatch} token={token} onClose={() => setOpenMatch(null)} onChange={() => void load()} />
    )}
    </>
  );
}
