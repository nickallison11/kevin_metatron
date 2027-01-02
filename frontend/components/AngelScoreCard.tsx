"use client";

import { useEffect, useState } from "react";
import { API_BASE, authJsonHeaders } from "@/lib/api";
import AngelRatingCard, { type AngelRating } from "@/components/startup/AngelRating";
import { card, eyebrow } from "@/components/startup/dashboardStyles";

type OwnRating = AngelRating & {
  /** False once the pitch or deck changed after this score. */
  up_to_date: boolean;
};

/** Angel Score, top of the dashboard's right-hand column. Asks for a new one
 * (an AI call) only when there's none yet or the pitch or deck changed since. */
export default function AngelScoreCard({ token }: { token: string }) {
  const [rating, setRating] = useState<OwnRating | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [working, setWorking] = useState(true);

  useEffect(() => {
    let gone = false;
    void (async () => {
      try {
        const res = await fetch(`${API_BASE}/angel-score`, { headers: authJsonHeaders(token) });
        if (!res.ok || gone) return;
        const saved = (await res.json()) as OwnRating | null;
        setRating(saved);
        if (saved?.up_to_date) return;
        const fresh = await fetch(`${API_BASE}/angel-score`, { method: "POST", headers: authJsonHeaders(token) });
        if (gone) return;
        if (fresh.ok) setRating((await fresh.json()) as OwnRating | null);
        else if (fresh.status === 422) {
          setRating(null);
          setNote((await fresh.text()).trim());
        }
      } catch {
        // Keeps the saved score; the next visit tries again.
      } finally {
        if (!gone) setWorking(false);
      }
    })();
    return () => {
      gone = true;
    };
  }, [token]);

  if (rating) return <AngelRatingCard rating={rating} updating={working} />;
  return (
    <section className={`${card} p-[22px]`}>
      <span className={`${eyebrow} text-[var(--text-muted)]`}>Angel Score</span>
      <div className="flex items-baseline gap-1">
        <span className="mono-num text-5xl font-semibold text-[var(--text-muted)]">{working ? "…" : "—"}</span>
        <span className="text-[var(--text-muted)]">/100</span>
      </div>
      {!working && <p className="text-sm leading-relaxed text-[var(--text-muted)]">{note || "Kevin scores you once your pitch is in."}</p>}
    </section>
  );
}
