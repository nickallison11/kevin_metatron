"use client";

// Match page (2026-12-12): the card Kevin links to on WhatsApp/Telegram.
// Signed for one person and one match, so it opens without signing in.

import { Suspense, use, useEffect, useState } from "react";
import { useSearchParams } from "next/navigation";
import { API_BASE } from "@/lib/api";
import { MatchCard, type MatchData } from "@/components/match/MatchCard";
import MetatronLoader from "@/components/MetatronLoader";

function MatchPage({ id }: { id: string }) {
  const params = useSearchParams();
  const query = `v=${encodeURIComponent(params.get("v") ?? "")}&t=${encodeURIComponent(params.get("t") ?? "")}`;
  const [data, setData] = useState<MatchData | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    fetch(`${API_BASE}/match-page/${id}?${query}`)
      .then(async (r) => (r.ok ? setData(await r.json()) : setError((await r.text()) || "This link isn't valid.")))
      .catch(() => setError("Couldn't load this match. Please try again."));
  }, [id, query]);

  if (error) return <p className="text-sm text-[var(--text-muted)]">{error}</p>;
  if (!data) return <MetatronLoader />;

  return (
    <MatchCard
      data={data}
      layout="phone"
      onAct={async (action, reason) => {
        const r = await fetch(`${API_BASE}/match-page/${id}/act?${query}`, {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ action, reason: reason ?? null }),
        }).catch(() => null);
        if (!r?.ok) throw new Error((await r?.text()) || "That didn't work. Please try again.");
        return ((await r.json()) as { status: MatchData["status"] }).status;
      }}
    />
  );
}

export default function MatchPageRoute({ params }: { params: Promise<{ id: string }> }) {
  const { id } = use(params);
  return (
    <main className="min-h-screen bg-[var(--bg)] text-[var(--text)]">
      <div className="mx-auto flex max-w-xl flex-col gap-5 px-5 py-5 sm:py-8">
        <header className="flex items-center gap-2.5 border-b border-[var(--border)] pb-3">
          {/* eslint-disable-next-line @next/next/no-img-element */}
          <img src="https://metatron.id/metatron-logo.png" alt="metatron" className="h-[42px] w-auto" />
          <span className="ml-auto text-sm text-[var(--text-muted)]">Kevin&apos;s match</span>
        </header>
        <Suspense fallback={null}>
          <MatchPage id={id} />
        </Suspense>
      </div>
    </main>
  );
}
