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
  tags: string[];
  details: string[];
  in_short: string | null;
  notes: string[];
  person_headline: string | null;
  person_photo: string | null;
  career: string[];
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
  // LinkedIn image links expire: fall back to initials.
  const [broken, setBroken] = useState(false);
  if (card.logo_url && !broken) {
    return (
      // eslint-disable-next-line @next/next/no-img-element
      <img
        src={card.logo_url}
        alt=""
        onError={() => setBroken(true)}
        className="h-14 w-14 shrink-0 rounded-[14px] object-cover sm:h-20 sm:w-20"
      />
    );
  }
  const initials = card.name
    .split(/\s+/)
    .slice(0, 2)
    .map((w) => w[0]?.toUpperCase() ?? "")
    .join("");
  return (
    <div className="flex h-14 w-14 shrink-0 items-center justify-center rounded-[14px] bg-metatron-accent/15 text-xl font-semibold text-[var(--accent-fg)] sm:h-20 sm:w-20 sm:text-2xl">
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
  const meta = [...card.tags, place].filter(Boolean).join(" · ");
  const link = "text-[var(--accent-fg)] hover:underline";
  const label = "font-mono text-[11px] uppercase tracking-[0.14em] text-[var(--text-muted)]";
  const hasActions = data.actions.length > 0 || asking !== null;

  return (
    <div className={`flex flex-col gap-5 ${hasActions ? "pb-28 sm:pb-0" : ""}`}>
      {data.viewer_name && <p className="-mt-2 text-sm text-[var(--text-muted)]">Prepared for {data.viewer_name}</p>}

      <div className="flex items-start gap-4">
        <Logo card={card} />
        <div className="flex min-w-0 flex-col gap-0.5">
          <h1 className="text-[22px] font-semibold leading-tight tracking-tight sm:text-2xl">{card.name}</h1>
          {card.headline && <span className="text-[15px] leading-snug text-[var(--text-muted)]">{card.headline}</span>}
          {card.person && <span className="text-sm text-[var(--text-muted)]">{card.person}</span>}
          {meta && <span className="text-sm text-[var(--text-muted)]">{meta}</span>}
          <div className="mt-1.5 flex flex-wrap gap-x-4 gap-y-1 text-sm">
            {card.linkedin_url && (
              <a href={card.linkedin_url} target="_blank" rel="noreferrer" className={link}>
                LinkedIn ↗
              </a>
            )}
            {card.website && (
              <a href={card.website.startsWith("http") ? card.website : `https://${card.website}`} target="_blank" rel="noreferrer" className={link}>
                Website ↗
              </a>
            )}
            {data.deck_url && (
              <a href={data.deck_url} target="_blank" rel="noreferrer" className={link}>
                Deck ↗
              </a>
            )}
          </div>
        </div>
      </div>

      {card.in_short && (
        <div className="relative rounded-[12px] border border-metatron-accent/40 bg-metatron-accent/[0.07] px-4 pb-3.5 pt-4">
          <span className="absolute -top-2.5 left-3 bg-[var(--bg)] px-1.5 font-mono text-[11px] uppercase tracking-[0.14em] text-[var(--accent-fg)]">
            In short
          </span>
          <p className="text-base leading-snug">{card.in_short}</p>
        </div>
      )}

      {data.why && (
        <section className="flex flex-col gap-1.5">
          <span className={label}>Why it fits · {data.score}%</span>
          <p className="text-[15px] leading-relaxed">{data.why}</p>
        </section>
      )}

      {(card.person_headline || card.career.length > 0) && card.person && (
        <section className="flex flex-col gap-2 border-t border-[var(--border)] pt-4">
          <span className={label}>{card.kind === "startup" ? "The founder" : "Who you'd meet"}</span>
          <div className="flex items-start gap-3">
            {card.person_photo && card.person_photo !== card.logo_url && (
              // eslint-disable-next-line @next/next/no-img-element
              <img
                src={card.person_photo}
                alt=""
                className="h-10 w-10 shrink-0 rounded-full object-cover"
                onError={(e) => (e.currentTarget.style.display = "none")}
              />
            )}
            <div className="flex min-w-0 flex-col gap-0.5">
              <span className="text-[15px] font-medium">{card.person.replace(/^Founder: /, "")}</span>
              {card.person_headline && <span className="text-sm leading-snug text-[var(--text-muted)]">{card.person_headline}</span>}
            </div>
          </div>
          {card.career.length > 0 && (
            <ul className="flex flex-col gap-1 text-sm">
              {card.career.map((c) => (
                <li key={c} className="text-[var(--text-muted)]">
                  {c}
                </li>
              ))}
            </ul>
          )}
        </section>
      )}

      {card.notes.length > 0 && (
        <section className="flex flex-col gap-2 border-t border-[var(--border)] pt-4">
          <span className={label}>Kevin&apos;s notes</span>
          <ol className="flex flex-col gap-2">
            {card.notes.map((n, i) => (
              <li key={n} className="flex gap-3 text-[15px] leading-snug">
                <span className="w-3 shrink-0 text-[var(--text-muted)]">{i + 1}</span>
                <span>{n}</span>
              </li>
            ))}
          </ol>
        </section>
      )}

      {card.details.length > 0 && (
        <div className="flex flex-col gap-1 border-t border-[var(--border)] pt-4 text-sm text-[var(--text-muted)]">
          {card.details.map((d) => (
            <span key={d}>{d}</span>
          ))}
        </div>
      )}

      {(error || STATUS_TEXT[data.status]) && (
        <div className="border-t border-[var(--border)] pt-4 text-sm">
          {error && <p className="text-[var(--danger)]">{error}</p>}
          {STATUS_TEXT[data.status] && <p className="text-[var(--text-muted)]">{STATUS_TEXT[data.status]}</p>}
        </div>
      )}

      {hasActions && (
        // On phones the buttons stay at the bottom of the screen.
        <div className="fixed inset-x-0 bottom-0 z-10 border-t border-[var(--border)] bg-[var(--bg)] px-5 pb-[max(1rem,env(safe-area-inset-bottom))] pt-3 sm:static sm:border-t sm:px-0 sm:pb-0 sm:pt-5">
          <div className="mx-auto flex max-w-xl flex-col gap-3">
            {asking ? (
              <>
                <span className="text-sm">What was missing?</span>
                <div className="flex flex-wrap gap-2">
                  {REASONS.map((r) => (
                    <button
                      key={r}
                      type="button"
                      onClick={() => setReason(reason === r ? null : r)}
                      className={`min-h-9 rounded-full border px-3 text-sm ${
                        reason === r ? "border-metatron-accent bg-metatron-accent/15" : "border-[var(--border)]"
                      }`}
                    >
                      {r}
                    </button>
                  ))}
                </div>
                <div className="grid grid-cols-2 gap-2">
                  <button type="button" className={btn} onClick={() => setAsking(null)}>
                    Back
                  </button>
                  <button type="button" className={btnPrimary} disabled={busy} onClick={() => void act(asking, reason)}>
                    {asking === "pass" ? "Pass" : "Decline"}
                  </button>
                </div>
              </>
            ) : (
              <div className="grid grid-cols-2 gap-2">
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
              </div>
            )}
          </div>
        </div>
      )}
    </div>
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
