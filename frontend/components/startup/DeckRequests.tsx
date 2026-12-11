"use client";

import { useCallback, useEffect, useState } from "react";
import { API_BASE, authHeaders } from "@/lib/api";

type DeckRequest = {
  id: string;
  status: "pending" | "approved" | "declined";
  message: string | null;
  created_at: string;
  name: string | null;
  firm: string | null;
};

const btn =
  "inline-flex min-h-10 items-center justify-center rounded-[10px] border border-[var(--overlay-12)] px-4 text-[13px] font-medium text-[var(--text)] hover:bg-[var(--overlay-4)] disabled:opacity-50";
const btnPrimary =
  "inline-flex min-h-10 items-center justify-center rounded-[10px] bg-metatron-accent px-4 text-[13px] font-semibold text-white hover:bg-metatron-accent-hover disabled:opacity-50";

/** Investors asking to see the founder's hidden deck. Renders nothing when there are none. */
export default function DeckRequests({ token }: { token: string }) {
  const [rows, setRows] = useState<DeckRequest[]>([]);
  const [busy, setBusy] = useState<string | null>(null);

  const load = useCallback(async () => {
    const res = await fetch(`${API_BASE}/deck-requests`, { headers: authHeaders(token) }).catch(() => null);
    if (res?.ok) setRows((await res.json()) as DeckRequest[]);
  }, [token]);

  useEffect(() => {
    void load();
  }, [load]);

  async function decide(id: string, approve: boolean) {
    setBusy(id);
    const res = await fetch(`${API_BASE}/deck-requests/${id}/${approve ? "approve" : "decline"}`, {
      method: "POST",
      headers: authHeaders(token),
    }).catch(() => null);
    setBusy(null);
    if (res?.ok) setRows((prev) => prev.map((r) => (r.id === id ? { ...r, status: approve ? "approved" : "declined" } : r)));
  }

  const pending = rows.filter((r) => r.status === "pending");
  if (pending.length === 0) return null;

  return (
    <section
      aria-label="Deck requests"
      className="flex flex-col gap-3 rounded-[var(--radius)] border border-[var(--border)] bg-[var(--bg-card)] p-5 shadow-[var(--card-shadow)]"
    >
      <span className="font-mono text-[11px] uppercase tracking-[0.14em] text-[var(--text-muted)]">
        Deck requests · {pending.length}
      </span>
      {pending.map((r) => (
        <div key={r.id} className="flex flex-wrap items-center gap-3 border-t border-[var(--border)] pt-3 first:border-t-0 first:pt-0">
          <div className="flex min-w-0 flex-1 basis-56 flex-col gap-0.5">
            <span className="text-sm font-semibold">
              {r.name || "Investor"}
              {r.firm ? <span className="font-normal text-[var(--text-muted)]"> · {r.firm}</span> : null}
            </span>
            {r.message && <span className="text-[13px] text-[var(--text-muted)]">{r.message}</span>}
          </div>
          <div className="flex gap-2">
            <button type="button" className={btn} disabled={busy === r.id} onClick={() => void decide(r.id, false)}>
              Decline
            </button>
            <button type="button" className={btnPrimary} disabled={busy === r.id} onClick={() => void decide(r.id, true)}>
              Share deck
            </button>
          </div>
        </div>
      ))}
    </section>
  );
}
