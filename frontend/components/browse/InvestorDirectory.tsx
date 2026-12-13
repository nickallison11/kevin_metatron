"use client";

import { useCallback, useEffect, useState } from "react";
import { ProBlurOverlay } from "@/components/FounderCard";
import { API_BASE, authHeaders, authJsonHeaders } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { type InvestorScore } from "@/components/investor/InvestorScore";
import { BrowseViews, type BrowseItem } from "@/components/browse/BrowseViews";

type InvestorPublic = {
  user_id: string;
  firm_name?: string | null;
  bio?: string | null;
  sectors?: string[] | null;
  stages?: string[] | null;
  ticket_size_min?: number | null;
  ticket_size_max?: number | null;
  country?: string | null;
  logo_url?: string | null;
  investor_score?: InvestorScore | null;
};
type ReviewSummary = { investor_user_id: string; review_count: number; avg_stars: number | null };

function ticket(inv: InvestorPublic): string | null {
  if (inv.ticket_size_min == null && inv.ticket_size_max == null) return null;
  return `$${inv.ticket_size_min ?? "?"} – $${inv.ticket_size_max ?? "?"}`;
}

/**
 * Browse Investors — every investor profile, searchable. Rendered inside the
 * founder and connector dashboards (and on the legacy /investors page).
 * Free accounts see the first two investors; the rest are blurred.
 */
export function InvestorDirectory({ detailBase }: { detailBase?: string }) {
  const { token, loading, isPro } = useAuth();
  const [rows, setRows] = useState<InvestorPublic[]>([]);
  const [loaded, setLoaded] = useState(false);
  const [sent, setSent] = useState<Record<string, "follow" | "intro_request">>({});
  const [ratings, setRatings] = useState<Record<string, ReviewSummary>>({});

  const load = useCallback(async () => {
    if (!token) return;
    try {
      const res = await fetch(`${API_BASE}/investor-profile/all`, { headers: authHeaders(token) });
      if (res.ok) setRows((await res.json()) as InvestorPublic[]);
      const rs = await fetch(`${API_BASE}/investor-profile/review-summaries`, { headers: authHeaders(token) });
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

  async function connect(toUserId: string, connectionType: "follow" | "intro_request") {
    if (!token) return;
    const res = await fetch(`${API_BASE}/connections`, {
      method: "POST",
      headers: authJsonHeaders(token),
      body: JSON.stringify({ to_user_id: toUserId, connection_type: connectionType }),
    });
    if (res.ok) setSent((s) => ({ ...s, [toUserId]: connectionType }));
  }


  const items: BrowseItem[] = rows.map((inv) => {
    const rating = ratings[inv.user_id];
    const sc = inv.investor_score?.score;
    return {
      id: inv.user_id,
      name: inv.firm_name || "Independent investor",
      logoUrl: inv.logo_url,
      place: inv.country ?? null,
      text: inv.bio?.trim() || null,
      chips: [
        ...(inv.stages ?? []).slice(0, 2),
        ...(inv.sectors ?? []).slice(0, 2),
        ticket(inv),
        rating && rating.avg_stars != null ? `★ ${rating.avg_stars.toFixed(1)} (${rating.review_count})` : null,
      ].filter(Boolean) as string[],
      score: sc != null ? `Investor Score ${sc}` : null,
      href: detailBase ? `${detailBase}/${inv.user_id}` : undefined,
      facets: {
        stages: inv.stages ?? [],
        sectors: inv.sectors ?? [],
        country: inv.country,
        chequeMin: inv.ticket_size_min,
        chequeMax: inv.ticket_size_max,
      },
    };
  });

  if (loading || !token) return null;

  return (
    <main className="min-w-0 flex-1">
      <section className="mx-auto flex max-w-5xl flex-col gap-6 p-6 md:p-10">
        <header className="flex flex-col gap-1.5">
          <span className="font-mono text-[11px] uppercase tracking-[0.14em] text-[var(--text-muted)]">Browse Investors</span>
          <h1 className="text-[28px] font-semibold tracking-tight text-[var(--text)]">Every investor on metatron</h1>
          <p className="text-sm text-[var(--text-muted)]">
            Search the full directory. Investors Kevin picked for you are on the Matches page.
          </p>
        </header>

        <BrowseViews
          storageKey="investors"
          items={items}
          token={token}
          emptyText={rows.length === 0 ? (loaded ? "No investor profiles yet." : "Loading…") : "No investors match that search."}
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
            const done = sent[it.id];
            return (
              <>
                <button
                  type="button"
                  disabled={Boolean(done)}
                  onClick={() => void connect(it.id, "follow")}
                  className="min-h-10 rounded-[10px] border border-[var(--overlay-12)] px-3.5 text-[13px] font-medium text-[var(--text)] hover:bg-[var(--overlay-4)] disabled:opacity-50"
                >
                  {done === "follow" ? "Following" : "Follow"}
                </button>
                <button
                  type="button"
                  disabled={Boolean(done)}
                  onClick={() => void connect(it.id, "intro_request")}
                  className="min-h-10 rounded-[10px] bg-metatron-accent px-3.5 text-[13px] font-semibold text-white hover:bg-metatron-accent-hover disabled:opacity-50"
                >
                  {done === "intro_request" ? "Requested" : "Connect"}
                </button>
              </>
            );
          }}
        />
      </section>
    </main>
  );
}
