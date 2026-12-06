"use client";

import { useEffect, useState } from "react";
import { API_BASE, apiFetch } from "@/lib/api";
import { getAccessToken } from "@/lib/tokenStore";

// Decks stored privately (since 2026-12-06) end in a 32-hex file id.
const PRIVATE_DECK = /\/deck\/[0-9a-f]{32}(?:\?|$)/;

type RequestState = "idle" | "requested" | "declined";

/**
 * "View deck" for any founder's deck. Public decks open straight away. A
 * hidden deck opens if the viewer has access (approved request or accepted
 * intro); otherwise the click sends the founder a deck request.
 */
export function TrackedDeckLink({
  startupUserId,
  href,
  className,
  children,
  deckPublic,
}: {
  startupUserId: string;
  href: string;
  className?: string;
  children: React.ReactNode;
  /** false when the founder has hidden the deck; shows "Request deck". */
  deckPublic?: boolean;
}) {
  const [state, setState] = useState<RequestState>("idle");
  const [busy, setBusy] = useState(false);
  // For a hidden deck, ask once whether this viewer already has access or a
  // request, so the button says View deck / Deck requested / Deck not shared.
  const [canView, setCanView] = useState(false);
  const isPrivate = PRIVATE_DECK.test(href);

  useEffect(() => {
    if (!isPrivate || deckPublic !== false || !getAccessToken()) return;
    let cancelled = false;
    void apiFetch(`/deck-requests/access/${startupUserId}`)
      .then(async (res) => {
        if (!res.ok || cancelled) return;
        const a = (await res.json()) as { can_view: boolean; request_status: string | null };
        if (cancelled) return;
        if (a.can_view) setCanView(true);
        else if (a.request_status === "pending") setState("requested");
        else if (a.request_status === "declined") setState("declined");
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [isPrivate, deckPublic, startupUserId]);

  function trackView() {
    const token = getAccessToken();
    fetch(`${API_BASE}/deck-views/${startupUserId}`, {
      method: "POST",
      headers: token ? { Authorization: `Bearer ${token}` } : {},
      keepalive: true,
    }).catch(() => {
      /* view tracking is best-effort, never block the link */
    });
  }

  async function openPrivate(e: React.MouseEvent) {
    // Signed-out visitors: public decks open directly.
    if (!getAccessToken()) return;
    e.preventDefault();
    if (busy || state !== "idle") return;
    setBusy(true);
    // Open the tab now so the browser doesn't block it after the request.
    const tab = window.open("", "_blank");
    try {
      const res = await apiFetch(`/deck-requests/open/${startupUserId}`);
      if (res.ok) {
        const { url } = (await res.json()) as { url: string };
        if (tab) tab.location.href = url;
        else window.location.href = url;
        return;
      }
      tab?.close();
      if (res.status !== 403) return;
      const req = await apiFetch(`/deck-requests`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ startup_user_id: startupUserId }),
      });
      if (req.ok) {
        const { status } = (await req.json()) as { status: string };
        if (status === "approved") {
          // Access already existed (e.g. an accepted intro): open it.
          const again = await apiFetch(`/deck-requests/open/${startupUserId}`);
          if (again.ok) window.open(((await again.json()) as { url: string }).url, "_blank");
          return;
        }
        setState(status === "declined" ? "declined" : "requested");
      }
    } catch {
      tab?.close();
    } finally {
      setBusy(false);
    }
  }

  if (isPrivate) {
    const label =
      state === "requested"
        ? "Deck requested"
        : state === "declined"
          ? "Deck not shared"
          : deckPublic === false && !canView
            ? "Request deck"
            : children;
    return (
      <a
        href={href}
        target="_blank"
        rel="noreferrer"
        className={className}
        onClick={openPrivate}
        aria-disabled={state !== "idle" || busy}
      >
        {label}
      </a>
    );
  }

  return (
    <a href={href} target="_blank" rel="noreferrer" className={className} onClick={trackView}>
      {children}
    </a>
  );
}
