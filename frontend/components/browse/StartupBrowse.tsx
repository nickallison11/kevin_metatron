"use client";

import Link from "next/link";
import { useEffect, useState } from "react";
import { getAccessToken } from "@/lib/tokenStore";
import { BrowseViews, type BrowseItem } from "@/components/browse/BrowseViews";
import type { StartupPublicSummary } from "@/components/StartupPublicCard";

/** Browse Startups results with the Cards / List / Feed / By fit switch. */
export function StartupBrowse({
  startups,
  detailBase,
}: {
  startups: StartupPublicSummary[];
  detailBase: string;
}) {
  const [token, setToken] = useState<string | null>(null);
  useEffect(() => setToken(getAccessToken()), []);

  const items: BrowseItem[] = startups.map((s) => ({
    id: s.user_id,
    name: s.company_name || "Unnamed company",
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

  return (
    <BrowseViews
      storageKey="startups"
      items={items}
      token={token}
      kind="startups"
      searchPlaceholder="Search name, sector or country"
      emptyText="No startups match those filters."
      actions={(it) => (
        <Link
          href={it.href ?? "#"}
          className="inline-flex min-h-10 items-center rounded-[10px] bg-metatron-accent px-4 text-[13px] font-semibold text-white hover:bg-metatron-accent-hover"
        >
          View
        </Link>
      )}
    />
  );
}
