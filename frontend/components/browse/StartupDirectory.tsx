import { API_BASE } from "@/lib/api";
import type { StartupPublicSummary } from "@/components/StartupPublicCard";
import { StartupBrowse } from "@/components/browse/StartupBrowse";

export type DirectoryParams = Record<string, string | undefined>;

async function fetchStartups(searchParams: DirectoryParams) {
  const params = new URLSearchParams();
  if (searchParams.sector) params.set("sector", searchParams.sector);
  if (searchParams.stage) params.set("stage", searchParams.stage);
  if (searchParams.country) params.set("country", searchParams.country);
  if (searchParams.sort) params.set("sort", searchParams.sort);

  try {
    const res = await fetch(`${API_BASE}/ratings/startups?${params.toString()}`, {
      next: { revalidate: 300 },
    });
    if (!res.ok) return [];
    return (await res.json()) as StartupPublicSummary[];
  } catch {
    return [];
  }
}


/**
 * Browse Startups — shared by the public /startups page and the in-app
 * investor/connector pages. `detailBase` is where each card links
 * (e.g. "/investor/startups"), so in-app browsing keeps the left nav.
 */
export async function StartupDirectory({
  params,
  detailBase,
  kevinPicks = false,
}: {
  params: DirectoryParams;
  detailBase: string;
  kevinPicks?: boolean;
}) {
  const startups = await fetchStartups(params);

  return (
    <main className="min-w-0 flex-1">
      <section className="mx-auto flex max-w-5xl flex-col gap-6 p-6 md:p-10">
        <header className="flex flex-col gap-1.5">
          <span className="font-mono text-[11px] uppercase tracking-[0.14em] text-[var(--text-muted)]">Browse Startups</span>
          <h1 className="text-[28px] font-semibold tracking-tight text-[var(--text)]">Every startup on metatron</h1>
        </header>

        <StartupBrowse
          startups={startups}
          detailBase={detailBase}
          kevinPicks={kevinPicks}
        />
      </section>
    </main>
  );
}
