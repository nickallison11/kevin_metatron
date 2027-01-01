"use client";

import { useCallback, useEffect, useState } from "react";
import { ProBlurOverlay } from "@/components/FounderCard";
import { API_BASE, authHeaders } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { chequeRange } from "@/lib/utils";
import { type InvestorScore } from "@/components/investor/InvestorScore";
import { BrowseViews, matchKey, type BrowseItem } from "@/components/browse/BrowseViews";
import { MatchDialog } from "@/components/match/MatchDialog";

type InvestorPublic = {
  user_id: string;
  firm_name?: string | null;
  bio?: string | null;
  sectors?: string[] | null;
  stages?: string[] | null;
  ticket_size_min?: number | null;
  ticket_size_max?: number | null;
  country?: string | null;
  countries?: string[];
  logo_url?: string | null;
  investor_score?: InvestorScore | null;
  verified?: boolean;
};
type ReviewSummary = { investor_user_id: string; review_count: number; avg_stars: number | null };
/** One of Kevin's matches for this founder (GET /kevin-matches). */
type KevinMatch = {
  id: string;
  matched_user_id: string | null;
  firm_name: string | null;
  one_liner: string | null;
  stage: string | null;
  sector: string | null;
  country: string | null;
  logo_url?: string | null;
  intro_requested_at: string | null;
  intro_accepted_at?: string | null;
  intro_passed_at?: string | null;
};

const short = (s: string | null | undefined, max: number) => (s && s.trim().length <= max ? s.trim() : null);
const split = (s: string | null) => (s ?? "").split(",").map((x) => x.trim()).filter(Boolean);

/**
 * Browse Investors — every investor profile, searchable. Rendered inside the
 * founder and connector dashboards (and on the legacy /investors page).
 * Free accounts see the first two investors; the rest are blurred.
 */
export function InvestorDirectory({ detailBase }: { detailBase?: string }) {
  const { token, loading, isPro } = useAuth();
  const [rows, setRows] = useState<InvestorPublic[]>([]);
  const [loaded, setLoaded] = useState(false);
  const [ratings, setRatings] = useState<Record<string, ReviewSummary>>({});
  const [matches, setMatches] = useState<KevinMatch[]>([]);
  const [openMatch, setOpenMatch] = useState<string | null>(null);

  const load = useCallback(async () => {
    if (!token) return;
    try {
      const get = (path: string) => fetch(`${API_BASE}${path}`, { headers: authHeaders(token) });
      const [res, km, rs] = await Promise.all([get("/investor-profile/all"), get("/kevin-matches"), get("/investor-profile/review-summaries")]);
      if (res.ok) setRows((await res.json()) as InvestorPublic[]);
      if (km.ok) setMatches((await km.json()) as KevinMatch[]);
      if (rs.ok) {
        const list = (await rs.json()) as ReviewSummary[];
        setRatings(Object.fromEntries(list.map((r) => [r.investor_user_id, r])));
      }
    } catch {
      /* shown as the empty state */
    } finally {
      setLoaded(true);
    }
  }, [token]);

  useEffect(() => {
    void load();
  }, [load]);

  // Kevin's match with each investor, by the key Browse uses.
  const matchFor = Object.fromEntries(matches.map((m) => [matchKey(m), m]));

  const platform: BrowseItem[] = rows.map((inv) => {
    const rating = ratings[inv.user_id];
    const sc = inv.investor_score?.score;
    return {
      id: inv.user_id,
      name: inv.firm_name || "Independent investor",
      verified: inv.verified,
      logoUrl: inv.logo_url,
      place: inv.countries?.join(", ") || null,
      text: inv.bio?.trim() || null,
      chips: [
        ...(inv.stages ?? []).slice(0, 2),
        ...(inv.sectors ?? []).slice(0, 2),
        chequeRange(inv.ticket_size_min, inv.ticket_size_max),
        rating && rating.avg_stars != null ? `★ ${rating.avg_stars.toFixed(1)} (${rating.review_count})` : null,
      ].filter(Boolean) as string[],
      score: sc != null ? `Investor Score ${sc}` : null,
      href: detailBase ? `${detailBase}/${inv.user_id}` : undefined,
      facets: {
        stages: inv.stages ?? [],
        sectors: inv.sectors ?? [],
        countries: inv.countries,
        chequeMin: inv.ticket_size_min,
        chequeMax: inv.ticket_size_max,
      },
    };
  });

  // Investors Kevin matched you with who aren't on metatron: no page, the
  // match opens in the popup. Listed only under "Your matches".
  const outside: BrowseItem[] = matches
    .filter((m) => !m.matched_user_id)
    .map((m) => ({
      id: matchKey(m),
      name: m.firm_name || "Investor",
      logoUrl: m.logo_url,
      // Their sector and country are free text from the directory ("All
      // technology sectors, with a strong focus on AI"): searchable, but kept
      // out of the chips and filters unless short.
      place: short(m.country, 24),
      text: m.one_liner?.trim() || null,
      chips: [...split(m.stage).slice(0, 2), short(split(m.sector)[0] ?? null, 24)].filter(Boolean) as string[],
      onOpen: () => setOpenMatch(m.id),
      matchOnly: true,
      facets: { stages: split(m.stage) },
      searchText: [m.sector, m.country].filter(Boolean).join(" "),
    }));
  const items = [...platform, ...outside];

  if (loading || !token) return null;

  return (
    <main className="min-w-0 flex-1">
      <section className="mx-auto flex max-w-5xl flex-col gap-6 p-6 md:p-10">
        <header className="flex flex-col gap-1.5">
          <span className="font-mono text-[11px] uppercase tracking-[0.14em] text-[var(--text-muted)]">Browse Investors</span>
          <h1 className="text-[28px] font-semibold tracking-tight text-[var(--text)]">Every investor on metatron</h1>
          <p className="text-sm text-[var(--text-muted)]">
            {matches.length > 0
              ? "Search the full directory, or turn on Your matches for Kevin’s picks."
              : "Search the full directory."}
          </p>
        </header>

        <BrowseViews
          storageKey="investors"
          items={items}
          token={token}
          loading={!loaded && rows.length === 0}
          emptyText={rows.length === 0 ? "No investor profiles yet." : "No investors match that search."}
          kind="investors"
          searchPlaceholder="Search firm, sector or country"
          wrap={(node, i) =>
            !isPro && i >= 2 ? (
              <div className="relative">
                {node}
                <ProBlurOverlay label="Upgrade to see all investors" />
              </div>
            ) : (
              node
            )
          }
          actions={(it) => {
            // Intros go through Kevin's match, so only matched investors get one.
            const m = matchFor[it.id];
            if (!m) return null;
            if (m.intro_accepted_at) return <span className="text-[13px] font-medium text-[var(--good)]">Connected</span>;
            if (m.intro_passed_at) return <span className="text-[13px] text-[var(--text-muted)]">Declined</span>;
            if (m.intro_requested_at) return <span className="text-[13px] text-[var(--text-muted)]">Intro requested</span>;
            return (
              <button
                type="button"
                onClick={() => setOpenMatch(m.id)}
                className="min-h-10 whitespace-nowrap rounded-[10px] bg-metatron-accent px-3.5 text-[13px] font-semibold text-white hover:bg-metatron-accent-hover"
              >
                Introduce us
              </button>
            );
          }}
        />
        <MatchDialog
          matchId={openMatch}
          token={token}
          onClose={() => setOpenMatch(null)}
          onChange={() => void load()}
        />
      </section>
    </main>
  );
}
