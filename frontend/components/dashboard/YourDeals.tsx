"use client";

// Every intro in one list, requested first, then connected, then closed, with
// a status chip per row; on both the investor and the founder dashboard. One row per person. Hidden until there
// is at least one intro.

import Link from "next/link";
import { LogoTile } from "@/components/LogoTile";

function ago(iso: string): string {
  const days = Math.floor((Date.now() - new Date(iso).getTime()) / 86400000);
  if (days <= 0) return "today";
  if (days === 1) return "yesterday";
  return `${days} days ago`;
}

export type Deal = {
  id: string;
  /** Null for someone outside metatron: no profile page to open. */
  other_user_id: string | null;
  direction: "sent" | "received";
  status: "requested" | "connected" | "declined" | "passed";
  requested_at: string;
  updated_at: string;
  name: string | null;
  one_liner: string | null;
  stage: string | null;
  sector: string | null;
  country: string | null;
  angel_score: number | null;
  logo_url: string | null;
  outcome: string | null;
  outcome_reason: string | null;
  /** From the user's own list (My Investors, My Founders). */
  own_contact?: boolean;
  /** Held back because Kevin emailed them this week: when it goes out. */
  goes_out?: string | null;
};

// What the investor told Kevin that closes a deal, and how each reads.
const CLOSING: Record<string, string> = { investing: "Invested", passed: "Passed", declined: "Passed", poor_match: "Passed", no_meeting: "No meeting" };
const OPEN_OUTCOME: Record<string, string> = { met: "Met", good_match: "Good fit", follow_up: "Following up", not_met_yet: "Not met yet" };
const REASON: Record<string, string> = {
  too_early: "too early",
  too_late: "too late",
  sector: "sector",
  ticket_size: "cheque size",
  traction: "traction",
  team: "team",
  geography: "geography",
  not_now: "not now",
};

export function column(d: Deal): "requested" | "connected" | "closed" {
  if (d.status === "declined" || d.status === "passed" || (d.outcome && CLOSING[d.outcome])) return "closed";
  return d.status === "connected" ? "connected" : "requested";
}

/** A cold message left unanswered for two weeks. */
const noReply = (d: Deal) => Boolean(d.own_contact) && !d.goes_out && Date.now() - new Date(d.requested_at).getTime() > 14 * 86400000;

function dealNote(d: Deal, otherSide: string): string {
  const col = column(d);
  if (d.goes_out) return `Goes out ${new Date(d.goes_out).toLocaleDateString("en-GB", { weekday: "long", day: "numeric", month: "long" })}`;
  if (col === "requested") return `${noReply(d) ? "No reply · requested" : "Requested"} ${ago(d.requested_at)}`;
  if (col === "connected") return d.outcome && OPEN_OUTCOME[d.outcome] ? OPEN_OUTCOME[d.outcome] : `Connected ${ago(d.updated_at)}`;
  const label = d.outcome && CLOSING[d.outcome] ? CLOSING[d.outcome] : d.status === "declined" ? `${otherSide} declined` : "You passed";
  const why = d.outcome_reason && REASON[d.outcome_reason];
  return why ? `${label} · ${why}` : label;
}

export function YourDeals({
  deals,
  base,
  title = "Your deals",
  otherSide,
}: {
  deals: Deal[] | null;
  /** Where a row links, e.g. "/investor/startups/". */
  base: string;
  title?: string;
  /** "Founder" or "Investor", for "Founder declined". */
  otherSide: string;
}) {
  if (!deals || deals.length === 0) return null;
  const order = { requested: 0, connected: 1, closed: 2 } as const;
  const rows = [...deals].sort(
    (a, b) => order[column(a)] - order[column(b)] || new Date(b.updated_at).getTime() - new Date(a.updated_at).getTime(),
  );
  const count = (c: keyof typeof order) => deals.filter((d) => column(d) === c).length;
  const summary = (
    [
      ["requested", "requested"],
      ["connected", "connected"],
      ["closed", "closed"],
    ] as const
  )
    .map(([c, label]) => [count(c), label] as const)
    .filter(([n]) => n > 0)
    .map(([n, label]) => `${n} ${label}`)
    .join(" · ");
  const chip: Record<keyof typeof order, [string, string]> = {
    requested: ["Requested", "bg-[var(--overlay-6)] text-[var(--text-muted)]"],
    connected: ["Connected", "bg-[var(--good-bg)] text-[var(--good)]"],
    closed: ["Closed", "bg-[var(--overlay-6)] text-[var(--text-muted)]"],
  };
  return (
    <section
      className="flex flex-col gap-1 rounded-[var(--radius)] border border-[var(--border)] bg-[var(--bg-card)] p-5 shadow-[var(--card-shadow)]"
    >
      <div className="flex flex-wrap items-baseline justify-between gap-2 pb-2">
        <h2 className="text-base font-semibold">{title}</h2>
        <span className="text-[13px] text-[var(--text-muted)]">{summary}</span>
      </div>
      {rows.map((d) => {
        const col = column(d);
        const nm = d.name || "Startup";
        const [chipLabel, chipClass] = col === "requested" && noReply(d) ? ["No reply", chip.requested[1]] : chip[col];
        const inner = (
          <>
            <LogoTile name={nm} url={d.logo_url} size={36} />
            <div className="flex min-w-0 flex-1 flex-col">
              <span className="truncate font-serif text-[19px] leading-tight text-[var(--text)]">{nm}</span>
              <span className={`truncate text-xs ${col === "closed" && d.outcome === "investing" ? "text-[var(--good)]" : "text-[var(--text-muted)]"}`}>
                {dealNote(d, otherSide)}
              </span>
            </div>
            <span className={`shrink-0 rounded-full px-2.5 py-1 font-mono text-[11px] ${chipClass}`}>{chipLabel}</span>
          </>
        );
        const rowClass = "flex min-h-14 items-center gap-3 border-t border-[var(--border)] py-2.5";
        return d.other_user_id ? (
          <Link key={d.id} href={`${base}${d.other_user_id}`} className={`${rowClass} -mx-2 rounded-lg px-2 hover:bg-[var(--overlay-3)]`}>
            {inner}
          </Link>
        ) : (
          <div key={d.id} className={rowClass}>
            {inner}
          </div>
        );
      })}
    </section>
  );
}
