"use client";

import Link from "next/link";
import { Fragment, isValidElement, useEffect, useMemo, useState, type ReactNode } from "react";
import { API_BASE, authHeaders } from "@/lib/api";
import { LogoTile } from "@/components/LogoTile";
import { CriteriaChip, type Criteria } from "@/components/match/Criteria";
import { COUNTRIES } from "@/lib/countries";
import { STAGES } from "@/lib/stages";
import MetatronLoader from "@/components/MetatronLoader";

export type BrowseItem = {
  id: string;
  name: string;
  /** Proved they belong to the firm or startup (its domain). */
  verified?: boolean;
  logoUrl?: string | null;
  place?: string | null;
  text?: string | null;
  chips: string[];
  /** e.g. "Angel Score 75" or "Investor Score 100". */
  score?: string | null;
  href?: string;
  /** No page of its own (an investor Kevin found outside metatron): the name opens this instead. */
  onOpen?: () => void;
  /** Only listed when "Your matches" is on. */
  matchOnly?: boolean;
  /** What the filters look at. */
  facets?: {
    stages?: string[];
    sectors?: string[];
    country?: string | null;
    /** An investor can be based in several. */
    countries?: string[];
    hasDeck?: boolean;
    chequeMin?: number | null;
    chequeMax?: number | null;
  };
  /** Extra text the search looks through. */
  searchText?: string;
};

const CHEQUES: { id: string; label: string; min: number; max: number }[] = [
  { id: "u100k", label: "Under $100k", min: 0, max: 100_000 },
  { id: "100k-1m", label: "$100k – $1M", min: 100_000, max: 1_000_000 },
  { id: "1m-5m", label: "$1M – $5M", min: 1_000_000, max: 5_000_000 },
  { id: "5m", label: "$5M+", min: 5_000_000, max: Number.MAX_SAFE_INTEGER },
];

const norm = (v: string) => v.trim().toLowerCase().replace(/[\s_]+/g, "-");
export const stageName = (v: string) =>
  STAGES.find((x) => x.v === norm(v))?.label ?? v.replace(/[-_]+/g, " ").replace(/\b\w/g, (c) => c.toUpperCase()).replace(/^Pre /, "Pre-");
const basedIn = (it: BrowseItem) => [it.facets?.country, ...(it.facets?.countries ?? [])].map((c) => c?.trim().toUpperCase()).filter((c): c is string => !!c);
export const countryName = (c: string) => COUNTRIES.find((x) => x.code === c.toUpperCase())?.name ?? c;

function FilterSelect({ label, value, options, onChange }: { label: string; value: string; options: [string, string][]; onChange: (v: string) => void }) {
  const on = value !== "";
  return (
    <label className="relative">
      <span className="sr-only">{label}</span>
      <select
        value={value}
        onChange={(e) => onChange(e.target.value)}
        className={`min-h-11 max-w-[13rem] cursor-pointer appearance-none truncate rounded-xl border px-3.5 pr-8 text-sm outline-none ${on ? "border-metatron-accent/50 bg-metatron-accent/15 text-[var(--text)]" : "border-[var(--border)] bg-[var(--bg-card)] text-[var(--text-muted)] hover:text-[var(--text)]"}`}
      >
        <option value="">{label}</option>
        {options.map(([v, l]) => (
          <option key={v} value={v}>
            {l}
          </option>
        ))}
      </select>
      <svg className="pointer-events-none absolute right-3 top-1/2 -translate-y-1/2 text-[var(--text-muted)]" width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.2" aria-hidden>
        <path d="M6 9l6 6 6-6" />
      </svg>
    </label>
  );
}

function FilterToggle({ label, on, onClick }: { label: string; on: boolean; onClick: () => void }) {
  return (
    <button
      type="button"
      aria-pressed={on}
      onClick={onClick}
      className={`min-h-11 rounded-xl border px-3.5 text-sm ${on ? "border-metatron-accent/50 bg-metatron-accent/15 font-medium text-[var(--text)]" : "border-[var(--border)] bg-[var(--bg-card)] text-[var(--text-muted)] hover:text-[var(--text)]"}`}
    >
      {label}
    </button>
  );
}

type View = "cards" | "list" | "feed" | "fit";
type Match = { id: string; matched_user_id: string | null; score: number; reasoning: string | null; criteria?: Criteria | null };

/** How Browse keys a match: the other account, or the match itself when they have none. */
export const matchKey = (m: { id: string; matched_user_id: string | null }) => m.matched_user_id ?? `match:${m.id}`;

const VIEWS: { id: View; label: string; needsMatches: boolean }[] = [
  { id: "cards", label: "Cards", needsMatches: false },
  { id: "list", label: "List", needsMatches: false },
  { id: "feed", label: "Feed", needsMatches: true },
  { id: "fit", label: "By fit", needsMatches: true },
];

const GROUPS: { title: string; min: number; max: number; tone: string }[] = [
  { title: "Strong fit", min: 80, max: 101, tone: "text-[var(--good)]" },
  { title: "Worth a look", min: 40, max: 80, tone: "text-[var(--star)]" },
  { title: "Outside your fit", min: 0, max: 40, tone: "text-[var(--text-muted)]" },
];

function Name({ item, className }: { item: BrowseItem; className: string }) {
  const name = item.onOpen ? (
    <button type="button" onClick={item.onOpen} className={`${className} text-left hover:underline`}>
      {item.name}
    </button>
  ) : item.href ? (
    <Link href={item.href} className={`${className} hover:underline`}>
      {item.name}
    </Link>
  ) : (
    <span className={className}>{item.name}</span>
  );
  if (!item.verified) return name;
  return (
    <span className="flex min-w-0 items-baseline gap-1.5">
      {name}
      <span className="shrink-0 text-[11px] font-medium text-[var(--good)]" title="Proved they belong to this company">
        Verified
      </span>
    </span>
  );
}

/**
 * Browse results with a Cards / List / Feed / By fit switch. Fit and Kevin's
 * reason come from the viewer's own matches; the chosen view is remembered.
 * `actions` renders each item's buttons; `wrap` can overlay an item (e.g. a
 * plan blur) by its position.
 */
export function BrowseViews({
  storageKey,
  items,
  token,
  actions,
  wrap,
  emptyText,
  loading = false,
  kind,
  searchPlaceholder,
  matchList,
}: {
  storageKey: string;
  items: BrowseItem[];
  token?: string | null;
  actions?: (item: BrowseItem) => ReactNode;
  wrap?: (node: ReactNode, index: number) => ReactNode;
  emptyText: string;
  /** Data still loading: show the loader instead of emptyText. */
  loading?: boolean;
  /** Startups get "Has deck"; investors get "Cheque size". */
  kind: "startups" | "investors";
  searchPlaceholder: string;
  /** Kevin's matches when the page already loads them; otherwise fetched here. */
  matchList?: Match[];
}) {
  const [q, setQ] = useState("");
  const [onlyMatches, setOnlyMatches] = useState(false);
  const [stage, setStage] = useState("");
  const [sector, setSector] = useState("");
  const [country, setCountry] = useState("");
  const [deck, setDeck] = useState(false);
  const [cheque, setCheque] = useState("");
  const [view, setView] = useState<View>("cards");
  const [matches, setMatches] = useState<Record<string, Match>>({});

  useEffect(() => {
    const v = localStorage.getItem(`metatron_view_${storageKey}`) as View | null;
    if (v && VIEWS.some((x) => x.id === v)) setView(v);
  }, [storageKey]);

  // ?mine=1 (from "All matches" and links in emails): only Kevin's matches.
  useEffect(() => {
    if (new URLSearchParams(window.location.search).get("mine") === "1") setOnlyMatches(true);
  }, []);

  useEffect(() => {
    if (matchList) setMatches(Object.fromEntries(matchList.map((m) => [matchKey(m), m])));
  }, [matchList]);

  useEffect(() => {
    if (!token || matchList) return;
    void fetch(`${API_BASE}/kevin-matches`, { headers: authHeaders(token) })
      .then((r) => (r.ok ? (r.json() as Promise<Match[]>) : []))
      .then((list) => setMatches(Object.fromEntries(list.map((m) => [matchKey(m), m]))))
      .catch(() => {});
  }, [token, matchList]);

  const hasMatches = Object.keys(matches).length > 0;
  const views = VIEWS.filter((v) => !v.needsMatches || token);
  const shown: View = views.some((v) => v.id === view) ? view : "cards";

  function choose(v: View) {
    setView(v);
    try {
      localStorage.setItem(`metatron_view_${storageKey}`, v);
    } catch {
      /* not remembered in private mode */
    }
  }

  const options = useMemo(() => {
    const st = new Map<string, string>();
    const se = new Map<string, string>();
    const co = new Map<string, string>();
    for (const it of items) {
      for (const v of it.facets?.stages ?? []) if (v.trim()) st.set(norm(v), stageName(v));
      for (const v of it.facets?.sectors ?? []) if (v.trim()) se.set(v.trim().toLowerCase(), v.trim());
      for (const c of basedIn(it)) co.set(c, countryName(c));
    }
    const order = (v: string) => {
      const i = STAGES.findIndex((x) => x.v === v);
      return i < 0 ? 99 : i;
    };
    return {
      stages: [...st.entries()].sort((a, b) => order(a[0]) - order(b[0])),
      sectors: [...se.entries()].sort((a, b) => a[1].localeCompare(b[1])),
      countries: [...co.entries()].sort((a, b) => a[1].localeCompare(b[1])),
    };
  }, [items]);

  // Filters, then best fit first; unmatched keep their order after.
  const sorted = useMemo(() => {
    const needle = q.trim().toLowerCase();
    const band = CHEQUES.find((c) => c.id === cheque);
    const list = items.filter((it) => {
      const f = it.facets ?? {};
      if (needle && ![it.name, it.text, it.place, it.searchText, ...it.chips].filter(Boolean).join(" ").toLowerCase().includes(needle)) return false;
      if (onlyMatches && !matches[it.id]) return false;
      if (it.matchOnly && !onlyMatches) return false;
      if (stage && !(f.stages ?? []).some((v) => norm(v) === stage)) return false;
      if (sector && !(f.sectors ?? []).some((v) => v.trim().toLowerCase() === sector)) return false;
      if (country && !basedIn(it).includes(country)) return false;
      if (deck && !f.hasDeck) return false;
      if (band) {
        if (f.chequeMin == null && f.chequeMax == null) return false;
        const lo = f.chequeMin ?? 0;
        const hi = f.chequeMax ?? Number.MAX_SAFE_INTEGER;
        if (hi < band.min || lo >= band.max) return false;
      }
      return true;
    });
    if (!hasMatches) return list;
    return [...list].sort((a, b) => (matches[b.id]?.score ?? -1) - (matches[a.id]?.score ?? -1));
  }, [items, matches, hasMatches, q, onlyMatches, stage, sector, country, deck, cheque]);

  const fitOf = (it: BrowseItem) => matches[it.id]?.score;
  // Keyed so wrapped items still render as a stable list.
  const W = (node: ReactNode, i: number) => (
    <Fragment key={isValidElement(node) && node.key != null ? node.key : i}>{wrap ? wrap(node, i) : node}</Fragment>
  );

  const toggle = (
    <div role="group" aria-label="View" className="flex gap-0.5 rounded-xl border border-[var(--border)] bg-[var(--bg-card)] p-[3px]">
      {views.map((v) => (
        <button
          key={v.id}
          type="button"
          aria-pressed={shown === v.id}
          onClick={() => choose(v.id)}
          className={`min-h-9 rounded-[9px] px-3 text-[13px] ${shown === v.id ? "bg-metatron-accent/25 font-medium text-[var(--text)]" : "text-[var(--text-muted)] hover:text-[var(--text)]"}`}
        >
          {v.label}
        </button>
      ))}
    </div>
  );

  let body: ReactNode;
  if (sorted.length === 0) {
    body = loading ? (
      <MetatronLoader />
    ) : (
      <p className="text-sm text-[var(--text-muted)]">{items.length > 0 ? "Nothing matches those filters." : emptyText}</p>
    );
  } else if (shown === "list") {
    body = (
      <div className="overflow-hidden rounded-[14px] border border-[var(--border)] bg-[var(--bg-card)]">
        {sorted.map((it, i) =>
          W(
            <article
              key={it.id}
              className="grid grid-cols-[44px_minmax(0,1fr)_auto] items-center gap-x-4 border-b border-[var(--border)] px-5 py-3.5 last:border-b-0 md:grid-cols-[44px_minmax(0,1fr)_150px_124px_auto] lg:grid-cols-[44px_minmax(0,1fr)_minmax(0,200px)_150px_124px_auto]"
            >
              <LogoTile name={it.name} url={it.logoUrl} size={44} />
              <div className="flex min-w-0 flex-col gap-0.5">
                <div className="flex min-w-0 items-baseline gap-2">
                  <Name item={it} className="truncate font-serif text-[19px] font-normal leading-tight text-[var(--text)]" />
                  {it.place && <span className="shrink-0 text-[13px] text-[var(--text-muted)]">{it.place}</span>}
                </div>
                <span className="truncate text-[13px] text-[var(--text-muted)]">{it.text || it.chips.join(", ") || "\u00a0"}</span>
              </div>
              <span className="hidden truncate text-[13px] text-[var(--text-muted)] lg:block">{it.chips.slice(0, 3).join(", ")}</span>
              <span className="hidden font-mono text-xs text-[var(--accent-fg)] md:block">{it.score}</span>
              <span className="hidden text-center md:block">
                <CriteriaChip criteria={matches[it.id]?.criteria} />
              </span>
              <div className="flex justify-end gap-2">{actions?.(it)}</div>
            </article>,
            i,
          ),
        )}
      </div>
    );
  } else if (shown === "feed") {
    body = (
      <div className="flex w-full flex-col gap-4">
        {sorted.map((it, i) =>
          W(
            <article key={it.id} className="flex flex-col gap-3.5 rounded-2xl border border-[var(--border)] bg-[var(--bg-card)] p-6 shadow-[var(--card-shadow)]">
              <div className="flex items-center gap-3.5">
                <LogoTile name={it.name} url={it.logoUrl} size={52} />
                <div className="flex min-w-0 flex-1 flex-col gap-0.5">
                  <Name item={it} className="text-lg font-semibold text-[var(--text)]" />
                  <span className="text-[13px] text-[var(--text-muted)]">{[it.place, ...it.chips.slice(0, 3)].filter(Boolean).join(" · ")}</span>
                </div>
                <CriteriaChip criteria={matches[it.id]?.criteria} big />
              </div>
              {it.text && <p className="text-[15px] leading-relaxed text-[var(--text)]">{it.text}</p>}
              {matches[it.id]?.reasoning && (
                <p className="text-sm leading-relaxed text-[var(--accent-fg)]">
                  <span className="font-mono text-[10px] uppercase tracking-[0.14em]">Kevin · </span>
                  {matches[it.id]!.reasoning}
                </p>
              )}
              <div className="flex flex-wrap items-center gap-2.5">
                {it.score && <span className="mr-auto font-mono text-xs text-[var(--accent-fg)]">{it.score}</span>}
                {actions?.(it)}
              </div>
            </article>,
            i,
          ),
        )}
      </div>
    );
  } else if (shown === "fit") {
    const unmatched = sorted.filter((it) => fitOf(it) == null);
    const groups = [
      ...GROUPS.map((g) => ({ ...g, rows: sorted.filter((it) => (fitOf(it) ?? -1) >= g.min && (fitOf(it) ?? -1) < g.max) })),
      { title: "Not matched yet", min: 0, max: 0, tone: "text-[var(--text-muted)]", rows: unmatched },
    ].filter((g) => g.rows.length > 0 || g.title === "Strong fit");
    let n = 0;
    body = (
      <div className="flex flex-col gap-7">
        {groups.map((g) => (
          <section key={g.title} className="flex flex-col gap-3">
            <div className="flex items-baseline gap-2.5">
              <h2 className="text-lg font-semibold">{g.title}</h2>
              <span className={`font-mono text-xs ${g.tone}`}>
                {g.rows.length}
              </span>
            </div>
            {g.rows.length === 0 ? (
              <p className="text-sm text-[var(--text-muted)]">None right now.</p>
            ) : (
              <div className="grid grid-cols-[repeat(auto-fill,minmax(260px,1fr))] gap-3">
                {g.rows.map((it) =>
                  W(
                    <div key={it.id} className="flex items-center gap-3 rounded-xl border border-[var(--border)] bg-[var(--bg-card)] px-4 py-3.5">
                      <LogoTile name={it.name} url={it.logoUrl} size={42} />
                      <div className="flex min-w-0 flex-1 flex-col gap-0.5">
                        <Name item={it} className="truncate font-serif text-[19px] font-normal leading-tight text-[var(--text)]" />
                        <span className="truncate text-xs text-[var(--text-muted)]">{[it.place, it.chips[0], it.score].filter(Boolean).join(" · ")}</span>
                        <span className="mt-1 flex empty:hidden">
                          <CriteriaChip criteria={matches[it.id]?.criteria} />
                        </span>
                      </div>
                    </div>,
                    n++,
                  ),
                )}
              </div>
            )}
          </section>
        ))}
      </div>
    );
  } else {
    body = (
      <div className="grid grid-cols-1 gap-3.5 sm:grid-cols-2 lg:grid-cols-3">
        {sorted.map((it, i) =>
          W(
            <article key={it.id} className="flex h-full flex-col gap-3.5 rounded-[14px] border border-[var(--border)] bg-[var(--bg-card)] p-5 shadow-[var(--card-shadow)]">
              <div className="flex items-start gap-3">
                <LogoTile name={it.name} url={it.logoUrl} size={48} />
                <div className="flex min-w-0 flex-1 flex-col gap-0.5">
                  <Name item={it} className="truncate font-serif text-[21px] font-normal leading-tight text-[var(--text)]" />
                  <div className="flex flex-wrap items-center gap-x-2 gap-y-1 empty:hidden">
                    {it.place && <span className="text-[13px] text-[var(--text-muted)]">{it.place}</span>}
                    <CriteriaChip criteria={matches[it.id]?.criteria} />
                  </div>
                </div>
              </div>
              <p className="line-clamp-3 text-sm leading-relaxed text-[var(--text-muted)]">{it.text || "No description yet."}</p>
              {it.chips.length > 0 && (
                <div className="flex flex-wrap gap-1.5">
                  {it.chips.map((c) => (
                    <span key={c} className="rounded-full bg-[var(--overlay-6)] px-2.5 py-1 text-xs text-[var(--text-muted)]">
                      {c}
                    </span>
                  ))}
                </div>
              )}
              <div className="mt-auto flex flex-wrap items-center gap-2 border-t border-[var(--border)] pt-3.5">
                {it.score && <span className="whitespace-nowrap rounded-md bg-metatron-accent/15 px-2 py-1 font-mono text-[11px] text-[var(--accent-fg)]">{it.score}</span>}
                <span className="ml-auto">{actions?.(it)}</span>
              </div>
            </article>,
            i,
          ),
        )}
      </div>
    );
  }

  const filtering = Boolean(q || onlyMatches || stage || sector || country || deck || cheque);
  return (
    <>
      <div className="flex flex-wrap items-center gap-2.5">
        <label className="flex min-h-11 min-w-0 flex-[1_1_260px] items-center gap-2 rounded-xl border border-[var(--border)] bg-[var(--bg-card)] px-3.5 text-[var(--text-muted)]">
          <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" aria-hidden>
            <circle cx="11" cy="11" r="7" />
            <path d="M20 20l-3.5-3.5" />
          </svg>
          <span className="sr-only">Search</span>
          <input
            value={q}
            onChange={(e) => setQ(e.target.value)}
            placeholder={searchPlaceholder}
            className="min-w-0 flex-1 bg-transparent text-sm text-[var(--text)] outline-none placeholder:text-[var(--text-muted)]"
          />
        </label>
        {hasMatches && <FilterToggle label="Your matches" on={onlyMatches} onClick={() => setOnlyMatches((v) => !v)} />}
        {options.stages.length > 0 && <FilterSelect label="Stage" value={stage} options={options.stages} onChange={setStage} />}
        {options.sectors.length > 0 && <FilterSelect label="Sector" value={sector} options={options.sectors} onChange={setSector} />}
        {kind === "investors" && <FilterSelect label="Cheque size" value={cheque} options={CHEQUES.map((c) => [c.id, c.label])} onChange={setCheque} />}
        {options.countries.length > 0 && <FilterSelect label="Country" value={country} options={options.countries} onChange={setCountry} />}
        {kind === "startups" && <FilterToggle label="Has deck" on={deck} onClick={() => setDeck((v) => !v)} />}
        {filtering && (
          <button
            type="button"
            onClick={() => {
              setQ("");
              setOnlyMatches(false);
              setStage("");
              setSector("");
              setCountry("");
              setDeck(false);
              setCheque("");
            }}
            className="min-h-11 px-2 text-sm text-[var(--accent-fg)] hover:underline"
          >
            Clear
          </button>
        )}
        <div className="ml-auto">{toggle}</div>
      </div>
      {body}
    </>
  );
}
