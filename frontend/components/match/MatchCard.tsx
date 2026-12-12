"use client";

// The one match card (2026-12-12): the same card on the WhatsApp/Telegram
// match page, the dashboards, the Matches pages and the profile pages.

import Link from "next/link";
import { useState } from "react";
import { LogoImg } from "@/components/LogoImg";

export type Card = {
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

export type MatchData = {
  viewer_name: string | null;
  viewer_role?: string | null;
  other_user_id?: string | null;
  side: "owner" | "recipient";
  card: Card;
  score: number;
  why: string | null;
  deck_url: string | null;
  status: "open" | "requested" | "accepted" | "declined" | "passed";
  actions: ("intro" | "pass" | "accept" | "decline")[];
};

export const REASONS = ["Sector", "Stage", "Cheque size", "Region", "Traction", "Not now"];

const STATUS_TEXT: Record<MatchData["status"], string> = {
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
      <LogoImg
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

/** Where the full profile of the person on the card lives, for this viewer. */
export function profileHref(d: MatchData): string | null {
  if (!d.other_user_id) return null;
  const base =
    d.viewer_role === "INVESTOR" ? "/investor" : d.viewer_role === "INTERMEDIARY" ? "/connector" : d.viewer_role === "STARTUP" ? "/startup" : null;
  if (!base) return null;
  return `${base}/${d.card.kind === "startup" ? "startups" : "investors"}/${d.other_user_id}`;
}

export type MatchAction = MatchData["actions"][number];

/**
 * Renders one match. `onAct` does the action and returns the new status (or
 * throws with a message). `sticky` keeps the buttons at the bottom of a phone
 * screen (the stand-alone page); `showProfile` adds the Full profile link.
 */
export function MatchCard({
  data,
  onAct,
  sticky = false,
  showProfile = true,
  onCard = false,
  onDeckOpen,
}: {
  data: MatchData;
  onAct: (action: MatchAction, reason?: string | null) => Promise<MatchData["status"]>;
  sticky?: boolean;
  showProfile?: boolean;
  /** Set when the card sits on a card surface rather than the page. */
  onCard?: boolean;
  /** Records the deck view for the founder. */
  onDeckOpen?: () => void;
}) {
  const [status, setStatus] = useState(data.status);
  const [actions, setActions] = useState(data.actions);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [asking, setAsking] = useState<"pass" | "decline" | null>(null);
  const [reason, setReason] = useState<string | null>(null);

  async function act(action: MatchAction, why?: string | null) {
    setBusy(true);
    setError(null);
    try {
      const next = await onAct(action, why ?? null);
      setStatus(next);
      setActions([]);
      setAsking(null);
    } catch (e) {
      setError(e instanceof Error && e.message ? e.message : "That didn't work. Please try again.");
    } finally {
      setBusy(false);
    }
  }

  const profile = showProfile ? profileHref(data) : null;
  const { card } = data;
  // "NG" -> "Nigeria"; anything longer is already a place name.
  const place =
    card.location && /^[A-Za-z]{2}$/.test(card.location)
      ? new Intl.DisplayNames(["en"], { type: "region" }).of(card.location.toUpperCase()) ?? card.location
      : card.location;
  const meta = [...card.tags, place].filter(Boolean).join(" · ");
  const link = "text-[var(--accent-fg)] hover:underline";
  const label = "font-mono text-[11px] uppercase tracking-[0.14em] text-[var(--text-muted)]";
  const hasActions = actions.length > 0 || asking !== null;

  return (
    <div className={`flex flex-col gap-5 ${hasActions && sticky ? "pb-28 sm:pb-0" : ""}`}>
      {sticky && data.viewer_name && <p className="-mt-2 text-sm text-[var(--text-muted)]">Prepared for {data.viewer_name}</p>}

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
            {profile && (
              <Link href={profile} className={link}>
                Full profile
              </Link>
            )}
            {data.deck_url && (
              <a onClick={onDeckOpen} href={data.deck_url} target="_blank" rel="noreferrer" className={link}>
                Deck ↗
              </a>
            )}
          </div>
        </div>
      </div>

      {card.in_short && (
        <div className="relative rounded-[12px] border border-metatron-accent/40 bg-metatron-accent/[0.07] px-4 pb-3.5 pt-4">
          <span className={`absolute -top-2.5 left-3 ${onCard ? "bg-[var(--bg-card)]" : "bg-[var(--bg)]"} px-1.5 font-mono text-[11px] uppercase tracking-[0.14em] text-[var(--accent-fg)]`}>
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

      {(error || STATUS_TEXT[status]) && (
        <div className="border-t border-[var(--border)] pt-4 text-sm">
          {error && <p className="text-[var(--danger)]">{error}</p>}
          {STATUS_TEXT[status] && <p className="text-[var(--text-muted)]">{STATUS_TEXT[status]}</p>}
        </div>
      )}

      {hasActions && (
        // On phones the buttons stay at the bottom of the screen.
        <div
          className={
            sticky
              ? "fixed inset-x-0 bottom-0 z-10 border-t border-[var(--border)] bg-[var(--bg)] px-5 pb-[max(1rem,env(safe-area-inset-bottom))] pt-3 sm:static sm:border-t sm:px-0 sm:pb-0 sm:pt-5"
              : "border-t border-[var(--border)] pt-5"
          }
        >
          <div className={`flex flex-col gap-3 ${sticky ? "mx-auto max-w-xl" : ""}`}>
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
                {actions.includes("pass") && (
                  <button type="button" className={btn} onClick={() => setAsking("pass")}>
                    Pass
                  </button>
                )}
                {actions.includes("decline") && (
                  <button type="button" className={btn} onClick={() => setAsking("decline")}>
                    Decline
                  </button>
                )}
                {actions.includes("intro") && (
                  <button type="button" className={btnPrimary} disabled={busy} onClick={() => void act("intro")}>
                    Introduce us
                  </button>
                )}
                {actions.includes("accept") && (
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
