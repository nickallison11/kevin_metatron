"use client";

import { useEffect } from "react";
import { createPortal } from "react-dom";
import { MatchCardLive } from "@/components/match/MatchCardLive";
import type { MatchData } from "@/components/match/MatchCard";

/**
 * The match card over the current page. Rendered on <body> so the page's
 * layers (the top bar is z-index 100) can't cover its top.
 */
export function MatchDialog({
  matchId,
  token,
  onClose,
  onChange,
}: {
  matchId: string | null;
  token: string;
  onClose: () => void;
  onChange?: (status: MatchData["status"]) => void;
}) {
  useEffect(() => {
    if (!matchId) return;
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [matchId, onClose]);

  if (!matchId || typeof document === "undefined") return null;
  return createPortal(
    <div className="fixed inset-0 z-[110] flex items-start justify-center overflow-y-auto px-4 py-8 sm:py-14" role="dialog" aria-modal="true">
      <div className="fixed inset-0 bg-black/60" onClick={onClose} />
      <div className="relative z-10 w-full max-w-xl rounded-2xl border border-[var(--border)] bg-[var(--bg-card)] p-6 shadow-[var(--card-shadow)]">
        <button
          type="button"
          onClick={onClose}
          aria-label="Close"
          className="absolute right-3 top-3 flex h-9 w-9 items-center justify-center rounded-full text-[var(--text-muted)] hover:bg-[var(--overlay-6)] hover:text-[var(--text)]"
        >
          <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" aria-hidden>
            <path d="M6 6l12 12M18 6L6 18" />
          </svg>
        </button>
        <MatchCardLive matchId={matchId} token={token} onChange={onChange} layout="phone" />
      </div>
    </div>,
    document.body,
  );
}
