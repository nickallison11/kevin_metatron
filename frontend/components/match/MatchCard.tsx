"use client";

// The one match card (2026-12-12). Two layouts from one component: "phone"
// for the WhatsApp/Telegram match page, "web" for the top of a company page
// and the dashboard spotlight.

import Link from "next/link";
import { useState } from "react";
import { LogoTile } from "@/components/LogoTile";
import { webHref } from "@/lib/webAddress";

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
  /** Angel Score (startup) or Investor Score (investor). */
  score: number | null;
  /** Key figures: [value, label]. */
  facts: [string, string][];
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
  /** Null for a message from someone's own list: not one of Kevin's matches. */
  score: number | null;
  own_contact?: boolean;
  why: string | null;
  deck_url: string | null;
  status: "open" | "requested" | "accepted" | "declined" | "passed";
  actions: ("intro" | "pass" | "accept" | "decline")[];
  /** How to reach them, once the intro is accepted. */
  contact?: { email: string; phone: string | null } | null;
};

export type MatchAction = MatchData["actions"][number];

const REASONS = ["Sector", "Stage", "Cheque size", "Region", "Traction", "Not now"];

const STATUS_TEXT: Record<MatchData["status"], string> = {
  open: "",
  requested: "Intro requested. Kevin will let you know when they reply.",
  accepted: "Intro accepted.",
  declined: "Declined.",
  passed: "Passed. Kevin will use this for your next matches.",
};

const btn =
  "inline-flex min-h-11 items-center justify-center rounded-[12px] border border-[var(--overlay-12)] px-5 text-sm font-medium text-[var(--text)] hover:bg-[var(--overlay-4)] disabled:opacity-50";
const btnPrimary =
  "inline-flex min-h-11 items-center justify-center rounded-[12px] bg-metatron-accent px-5 text-sm font-semibold text-white hover:bg-metatron-accent-hover disabled:opacity-50";

/** "NG" -> "Nigeria"; anything longer is already a place name. */
function placeName(v: string | null): string | null {
  if (!v) return null;
  if (!/^[A-Za-z]{2}$/.test(v)) return v;
  try {
    return new Intl.DisplayNames(["en"], { type: "region" }).of(v.toUpperCase()) ?? v;
  } catch {
    return v;
  }
}

function Logo({ card, size }: { card: Card; size: number }) {
  return <LogoTile name={card.name} url={card.logo_url} size={size} />;
}

/** Where the full profile of the person on the card lives, for this viewer. */
export function profileHref(d: MatchData): string | null {
  if (!d.other_user_id) return null;
  const base =
    d.viewer_role === "INVESTOR" ? "/investor" : d.viewer_role === "INTERMEDIARY" ? "/connector" : d.viewer_role === "STARTUP" ? "/startup" : null;
  if (!base) return null;
  return `${base}/${d.card.kind === "startup" ? "startups" : "investors"}/${d.other_user_id}`;
}

function ScoreTiles({ data, className }: { data: MatchData; className: string }) {
  const label = data.card.kind === "startup" ? "Angel Score" : "Investor Score";
  return (
    <div className={className}>
      {data.score != null && (
        <div className="rounded-xl bg-[var(--good-bg)] px-4 py-2.5 text-center">
          <div className="font-mono text-2xl text-[var(--good)]">{data.score}%</div>
          <div className="text-[11px] text-[var(--text-muted)]">fit</div>
        </div>
      )}
      {data.card.score != null && (
        <div className="rounded-xl bg-metatron-accent/15 px-4 py-2.5 text-center">
          <div className="font-mono text-2xl text-[var(--accent-fg)]">{data.card.score}</div>
          <div className="text-[11px] text-[var(--text-muted)]">{label}</div>
        </div>
      )}
    </div>
  );
}

/**
 * Renders one match. `onAct` does the action and returns the new status (or
 * throws with a message).
 */
export function MatchCard({
  data,
  onAct,
  layout,
  showProfile = true,
  onDeckOpen,
}: {
  data: MatchData;
  onAct: (action: MatchAction, reason?: string | null) => Promise<MatchData["status"]>;
  layout: "web" | "phone";
  /** Adds the Full profile link (not on the profile page itself). */
  showProfile?: boolean;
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

  const { card } = data;
  const phone = layout === "phone";
  const profile = showProfile ? profileHref(data) : null;
  const meta = [...card.tags, placeName(card.location)].filter(Boolean).join(" · ");
  const facts = (card.facts ?? []).map(([v, l]) => [l === "country" || l === "based in" ? (placeName(v) ?? v) : v, l] as const);
  const link = "text-[var(--accent-fg)] hover:underline";
  const hasActions = actions.length > 0 || asking !== null;
  const who = card.person?.replace(/^Founder: /, "");

  const links = (
    <div className="flex flex-wrap gap-x-4 gap-y-1 text-sm">
      {data.deck_url && (
        <a onClick={onDeckOpen} href={data.deck_url} target="_blank" rel="noreferrer" className={link}>
          Deck
        </a>
      )}
      {card.website && (
        <a href={card.website.startsWith("http") ? card.website : `https://${card.website}`} target="_blank" rel="noreferrer" className={link}>
          Website
        </a>
      )}
      {card.linkedin_url && (
        <a href={webHref(card.linkedin_url)} target="_blank" rel="noreferrer" className={link}>
          LinkedIn
        </a>
      )}
      {profile && (
        <Link href={profile} className={link}>
          Full profile
        </Link>
      )}
    </div>
  );

  const buttons = asking ? (
    <div className="flex w-full flex-col gap-3">
      <span className="text-sm">What was missing?</span>
      <div className="flex flex-wrap gap-2">
        {REASONS.map((r) => (
          <button
            key={r}
            type="button"
            onClick={() => setReason(reason === r ? null : r)}
            className={`min-h-9 rounded-full border px-3 text-sm ${reason === r ? "border-metatron-accent bg-metatron-accent/15" : "border-[var(--border)]"}`}
          >
            {r}
          </button>
        ))}
      </div>
      <div className={phone ? "grid grid-cols-2 gap-2" : "flex justify-end gap-2"}>
        <button type="button" className={btn} onClick={() => setAsking(null)}>
          Back
        </button>
        <button type="button" className={btnPrimary} disabled={busy} onClick={() => void act(asking, reason)}>
          {asking === "pass" ? "Pass" : "Decline"}
        </button>
      </div>
    </div>
  ) : (
    <div className={phone ? "grid grid-cols-[1fr_2fr] gap-2" : "flex flex-wrap justify-end gap-2.5"}>
      {actions.includes("pass") && (
        <button type="button" className={`${btn} ${phone ? "" : "min-w-[110px]"}`} onClick={() => setAsking("pass")}>
          Pass
        </button>
      )}
      {actions.includes("decline") && (
        <button type="button" className={`${btn} ${phone ? "" : "min-w-[110px]"}`} onClick={() => setAsking("decline")}>
          Decline
        </button>
      )}
      {actions.includes("intro") && (
        <button type="button" className={`${btnPrimary} ${phone ? "" : "min-w-[200px]"}`} disabled={busy} onClick={() => void act("intro")}>
          Introduce us
        </button>
      )}
      {actions.includes("accept") && (
        <button type="button" className={`${btnPrimary} ${phone ? "" : "min-w-[200px]"}`} disabled={busy} onClick={() => void act("accept")}>
          Accept intro
        </button>
      )}
    </div>
  );

  const statusLine = (error || STATUS_TEXT[status]) && (
    <div className="text-sm">
      {error && <p className="text-[var(--danger)]">{error}</p>}
      {STATUS_TEXT[status] && <p className="text-[var(--text-muted)]">{STATUS_TEXT[status]}</p>}
      {status === "accepted" && data.contact && (
        <p className="mt-1 flex flex-wrap gap-x-4 gap-y-1">
          <a href={`mailto:${data.contact.email}`} className="font-medium text-[var(--accent-fg)] hover:underline">
            {data.contact.email}
          </a>
          {data.contact.phone && (
            <a href={`tel:${data.contact.phone.replace(/[^+\d]/g, "")}`} className="font-medium text-[var(--accent-fg)] hover:underline">
              {data.contact.phone}
            </a>
          )}
        </p>
      )}
    </div>
  );

  const person = who && (card.person_headline || card.career.length > 0) && (
    <div className="flex items-start gap-3">
      {card.person_photo && card.person_photo !== card.logo_url && (
        // eslint-disable-next-line @next/next/no-img-element
        <img src={card.person_photo} alt="" className="h-10 w-10 shrink-0 rounded-full object-cover" onError={(e) => (e.currentTarget.style.display = "none")} />
      )}
      <div className="flex min-w-0 flex-col gap-0.5 text-sm">
        <span>
          <span className="text-[var(--text-muted)]">{card.kind === "startup" ? "Founder · " : "You'd meet · "}</span>
          <span className="font-medium">{who}</span>
        </span>
        {card.person_headline && <span className="text-[var(--text-muted)]">{card.person_headline}</span>}
        {card.career.length > 0 && <span className="text-[var(--text-muted)]">{card.career.join(" · ")}</span>}
      </div>
    </div>
  );

  const factTiles = facts.length > 0 && (
    <div className={phone ? "grid grid-cols-2 gap-2" : "grid grid-cols-1 gap-2"}>
      {facts.map(([v, l]) => (
        <div key={l} className="rounded-xl bg-[var(--overlay-4)] px-3.5 py-2.5">
          <div className="text-base font-semibold">{v}</div>
          <div className="text-xs text-[var(--text-muted)]">{l}</div>
        </div>
      ))}
    </div>
  );

  const why = data.why && (
    <div className="flex flex-col gap-1.5 border-l-[3px] border-metatron-accent py-0.5 pl-4">
      <span className="text-[13px] font-semibold text-[var(--accent-fg)]">{data.own_contact ? (data.side === "owner" ? "Your message" : "Their message") : "Why it fits you"}</span>
      <p className="whitespace-pre-line text-[15px] leading-relaxed text-[var(--text)] opacity-90">{data.why}</p>
    </div>
  );

  if (phone) {
    return (
      <div className={`flex flex-col gap-5 ${hasActions ? "pb-28 sm:pb-0" : ""}`}>
        {data.viewer_name && <p className="-mt-2 text-sm text-[var(--text-muted)]">Prepared for {data.viewer_name}</p>}
        <div className="flex items-center gap-3.5">
          <Logo card={card} size={56} />
          <div className="flex min-w-0 flex-col gap-0.5">
            <h1 className="text-[22px] font-semibold leading-tight tracking-tight">{card.name}</h1>
            {meta && <span className="text-[13px] text-[var(--text-muted)]">{meta}</span>}
          </div>
        </div>
        <ScoreTiles data={data} className="grid grid-cols-2 gap-2.5" />
        {card.headline && <p className="text-base leading-snug">{card.headline}</p>}
        {why}
        {factTiles}
        {links}
        {person}
        {statusLine}
        {hasActions && (
          // On phones the buttons stay at the bottom of the screen.
          <div className="fixed inset-x-0 bottom-0 z-10 border-t border-[var(--border)] bg-[var(--bg)] px-5 pb-[max(1rem,env(safe-area-inset-bottom))] pt-3 sm:static sm:border-0 sm:bg-transparent sm:px-0 sm:pb-0 sm:pt-0">
            <div className="mx-auto max-w-xl">{buttons}</div>
          </div>
        )}
      </div>
    );
  }

  return (
    <div className="flex flex-col gap-5">
      <div className="flex flex-wrap items-center gap-4">
        <Logo card={card} size={72} />
        <div className="flex min-w-0 flex-[1_1_280px] flex-col gap-1">
          <h1 className="text-[28px] font-semibold leading-tight tracking-tight">{card.name}</h1>
          {meta && <span className="text-sm text-[var(--text-muted)]">{meta}</span>}
        </div>
        <ScoreTiles data={data} className="flex gap-2.5" />
      </div>
      {card.headline && <p className="text-lg leading-relaxed">{card.headline}</p>}
      {(why || factTiles) && (
        <div className="grid items-start gap-6 md:grid-cols-[minmax(0,1.6fr)_minmax(0,1fr)]">
          {why || <span />}
          {factTiles}
        </div>
      )}
      {person}
      {statusLine}
      <div className="flex flex-wrap items-center gap-3 border-t border-[var(--border)] pt-5">
        {links}
        {hasActions && <div className="ml-auto flex min-w-0 basis-full justify-end sm:basis-auto sm:flex-1">{buttons}</div>}
      </div>
    </div>
  );
}
