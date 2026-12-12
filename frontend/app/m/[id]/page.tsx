"use client";

// Match page (2026-12-12): the card Kevin links to on WhatsApp/Telegram.
// Signed for one person and one match, so it opens without signing in.

import { Suspense, use, useEffect, useState } from "react";
import { useSearchParams } from "next/navigation";
import { API_BASE } from "@/lib/api";

type Card = {
  kind: "startup" | "investor";
  name: string;
  person: string | null;
  headline: string | null;
  location: string | null;
  logo_url: string | null;
  website: string | null;
  linkedin_url: string | null;
  details: string[];
  in_short: string | null;
  notes: string[];
};

type Data = {
  viewer_name: string | null;
  side: "owner" | "recipient";
  card: Card;
  score: number;
  why: string | null;
  deck_url: string | null;
  status: "open" | "requested" | "accepted" | "declined" | "passed";
  actions: ("intro" | "pass" | "accept" | "decline")[];
};

const REASONS = ["Sector", "Stage", "Cheque size", "Region", "Traction", "Not now"];

const STATUS_TEXT: Record<Data["status"], string> = {
  open: "",
  requested: "Intro requested. Kevin will let you know when they reply.",
  accepted: "Intro accepted. Kevin has shared your details with each other.",
  declined: "Declined.",
  passed: "Passed. Kevin will use this for your next matches.",
};

const btn =
  "inline-flex min-h-11 items-center justify-center rounded-[12px] border border-[var(--border)] px-5 text-sm font-medium text-[var(--text)] hover:bg-[var(--overlay-4)] disabled:opacity-50";
const btnPrimary =
  "inline-flex min-h-11 items-center justify-center rounded-[12px] bg-metatron-accent px-5 text-sm font-semibold text-white hover:bg-metatron-accent-hover disabled:opacity-50";

function Logo({ card }: { card: Card }) {
  if (card.logo_url) {
    // eslint-disable-next-line @next/next/no-img-element
    return <img src={card.logo_url} alt="" className="h-24 w-24 shrink-0 rounded-[16px] object-cover" />;
  }
  const initials = card.name
    .split(/\s+/)
    .slice(0, 2)
    .map((w) => w[0]?.toUpperCase() ?? "")
    .join("");
  return (
    <div className="flex h-24 w-24 shrink-0 items-center justify-center rounded-[16px] bg-metatron-accent/15 text-2xl font-semibold text-[var(--accent-fg)]">
      {initials}
    </div>
  );
}

function MatchPage({ id }: { id: string }) {
  const params = useSearchParams();
  const query = `v=${encodeURIComponent(params.get("v") ?? "")}&t=${encodeURIComponent(params.get("t") ?? "")}`;
  const [data, setData] = useState<Data | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [asking, setAsking] = useState<"pass" | "decline" | null>(null);
  const [reason, setReason] = useState<string | null>(null);

  useEffect(() => {
    fetch(`${API_BASE}/match-page/${id}?${query}`)
      .then(async (r) => (r.ok ? setData(await r.json()) : setError((await r.text()) || "This link isn't valid.")))
      .catch(() => setError("Couldn't load this match. Please try again."));
  }, [id, query]);

  async function act(action: Data["actions"][number], why?: string | null) {
    setBusy(true);
    const r = await fetch(`${API_BASE}/match-page/${id}/act?${query}`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ action, reason: why ?? null }),
    }).catch(() => null);
    setBusy(false);
    if (!r?.ok) {
      setError((await r?.text()) || "That didn't work. Please try again.");
      return;
    }
    const { status } = await r.json();
    setAsking(null);
    setData((d) => (d ? { ...d, status, actions: [] } : d));
  }

  if (error && !data) {
    return <p className="text-sm text-[var(--text-muted)]">{error}</p>;
  }
  if (!data) {
    return <p className="text-sm text-[var(--text-muted)]">Loading…</p>;
  }

  const { card } = data;
  // "NG" -> "Nigeria"; anything longer is already a place name.
  const place =
    card.location && /^[A-Za-z]{2}$/.test(card.location)
      ? new Intl.DisplayNames(["en"], { type: "region" }).of(card.location.toUpperCase()) ?? card.location
      : card.location;
  const sub = [card.headline, card.person].filter(Boolean);

  return (
    <div className="flex flex-col gap-6">
      <div className="flex items-start gap-5">
        <Logo card={card} />
        <div className="flex min-w-0 flex-col gap-1">
          <h1 className="text-2xl font-semibold tracking-tight">{card.name}</h1>
          {sub.map((s) => (
            <span key={s} className="text-[15px] text-[var(--text-muted)]">
              {s}
            </span>
          ))}
          {place && <span className="text-sm text-[var(--text-muted)]">{place}</span>}
          <div className="mt-1 flex flex-wrap gap-3 text-sm">
            {card.linkedin_url && (
              <a href={card.linkedin_url} target="_blank" rel="noreferrer" className="text-[var(--accent-fg)] hover:underline">
                LinkedIn ↗
              </a>
            )}
            {card.website && (
              <a
                href={card.website.startsWith("http") ? card.website : `https://${card.website}`}
                target="_blank"
                rel="noreferrer"
                className="text-[var(--accent-fg)] hover:underline"
              >
                Website ↗
              </a>
            )}
            {data.deck_url && (
              <a href={data.deck_url} target="_blank" rel="noreferrer" className="text-[var(--accent-fg)] hover:underline">
                Deck ↗
              </a>
            )}
          </div>
        </div>
      </div>

      {card.in_short && (
        <div className="relative rounded-[12px] border border-metatron-accent/40 bg-metatron-accent/[0.07] px-4 pb-4 pt-5">
          <span className="absolute -top-2.5 left-3 bg-[var(--bg)] px-1.5 font-mono text-[11px] uppercase tracking-[0.14em] text-[var(--accent-fg)]">
            In short
          </span>
          <p className="text-[17px] leading-snug">{card.in_short}</p>
        </div>
      )}

      {card.details.length > 0 && (
        <div className="flex flex-col gap-1 border-t border-[var(--border)] pt-4 text-sm text-[var(--text-muted)]">
          {card.details.map((d) => (
            <span key={d}>{d}</span>
          ))}
        </div>
      )}

      {card.notes.length > 0 && (
        <section className="flex flex-col gap-2 border-t border-[var(--border)] pt-4">
          <span className="font-mono text-[11px] uppercase tracking-[0.14em] text-[var(--text-muted)]">Kevin&apos;s notes</span>
          <ol className="flex flex-col gap-2">
            {card.notes.map((n, i) => (
              <li key={n} className="flex gap-3 text-[15px] leading-snug">
                <span className="text-[var(--text-muted)]">{i + 1}</span>
                <span>{n}</span>
              </li>
            ))}
          </ol>
        </section>
      )}

      {data.why && (
        <section className="flex flex-col gap-2 border-t border-[var(--border)] pt-4">
          <span className="font-mono text-[11px] uppercase tracking-[0.14em] text-[var(--text-muted)]">
            Why it fits · {data.score}%
          </span>
          <p className="text-[15px] leading-relaxed">{data.why}</p>
        </section>
      )}

      <div className="flex flex-col gap-3 border-t border-[var(--border)] pt-5">
        {error && <p className="text-sm text-[var(--danger)]">{error}</p>}
        {STATUS_TEXT[data.status] && <p className="text-sm text-[var(--text-muted)]">{STATUS_TEXT[data.status]}</p>}

        {asking ? (
          <div className="flex flex-col gap-3">
            <span className="text-sm">What was missing?</span>
            <div className="flex flex-wrap gap-2">
              {REASONS.map((r) => (
                <button
                  key={r}
                  type="button"
                  onClick={() => setReason(reason === r ? null : r)}
                  className={`min-h-10 rounded-full border px-3.5 text-sm ${
                    reason === r ? "border-metatron-accent bg-metatron-accent/15" : "border-[var(--border)]"
                  }`}
                >
                  {r}
                </button>
              ))}
            </div>
            <div className="flex gap-2">
              <button type="button" className={btnPrimary} disabled={busy} onClick={() => void act(asking, reason)}>
                {asking === "pass" ? "Pass" : "Decline"}
              </button>
              <button type="button" className={btn} onClick={() => setAsking(null)}>
                Back
              </button>
            </div>
          </div>
        ) : (
          data.actions.length > 0 && (
            <div className="flex flex-wrap gap-2">
              {data.actions.includes("intro") && (
                <button type="button" className={btnPrimary} disabled={busy} onClick={() => void act("intro")}>
                  Introduce us
                </button>
              )}
              {data.actions.includes("accept") && (
                <button type="button" className={btnPrimary} disabled={busy} onClick={() => void act("accept")}>
                  Accept intro
                </button>
              )}
              {data.actions.includes("pass") && (
                <button type="button" className={btn} onClick={() => setAsking("pass")}>
                  Pass
                </button>
              )}
              {data.actions.includes("decline") && (
                <button type="button" className={btn} onClick={() => setAsking("decline")}>
                  Decline
                </button>
              )}
            </div>
          )
        )}
      </div>
    </div>
  );
}

export default function MatchPageRoute({ params }: { params: Promise<{ id: string }> }) {
  const { id } = use(params);
  return (
    <main className="min-h-screen bg-[var(--bg)] text-[var(--text)]">
      <div className="mx-auto flex max-w-xl flex-col gap-6 px-5 py-8">
        <header className="flex items-center justify-between border-b border-[var(--border)] pb-4">
          {/* eslint-disable-next-line @next/next/no-img-element */}
          <img src="https://metatron.id/metatron-logo.png" alt="metatron" className="h-[42px] w-auto" />
          <span className="text-sm text-[var(--text-muted)]">Kevin&apos;s match</span>
        </header>
        <Suspense fallback={null}>
          <MatchPage id={id} />
        </Suspense>
      </div>
    </main>
  );
}
