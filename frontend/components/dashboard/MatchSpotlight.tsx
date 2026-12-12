"use client";

import Link from "next/link";
import { useCallback, useEffect, useMemo, useState } from "react";
import { API_BASE, authJsonHeaders } from "@/lib/api";
import { LogoTile } from "@/components/LogoTile";

export type SpotlightMatch = {
  id: string;
  matched_user_id: string;
  match_type: string;
  score: number;
  reasoning: string | null;
  generated_at: string;
  firm_name: string | null;
  company_name: string | null;
  one_liner: string | null;
  stage: string | null;
  sector: string | null;
  country: string | null;
  angel_score: number | null;
  intro_requested_at?: string | null;
  deck_url?: string | null;
  logo_url?: string | null;
};

const PASSED_KEY = "metatron_passed_matches";
const btn =
  "inline-flex min-h-[52px] flex-1 basis-36 items-center justify-center rounded-[14px] border border-[var(--overlay-12)] px-4 text-[15px] font-medium text-[var(--text)] hover:bg-[var(--overlay-4)] disabled:opacity-50";

function readPassed(): string[] {
  try {
    return JSON.parse(localStorage.getItem(PASSED_KEY) ?? "[]") as string[];
  } catch {
    return [];
  }
}

/**
 * Kevin's picks, one at a time (investor dashboard). Request intro, open the
 * deck or pass; Pass hides the match on this device.
 */
export function MatchSpotlight({
  token,
  detailBase,
  onIntroRequested,
  onCount,
}: {
  token: string;
  detailBase: string;
  onIntroRequested?: () => void;
  onCount?: (newThisWeek: number) => void;
}) {
  const [matches, setMatches] = useState<SpotlightMatch[] | null>(null);
  const [passed, setPassed] = useState<string[]>([]);
  const [i, setI] = useState(0);
  const [busy, setBusy] = useState(false);
  const [msg, setMsg] = useState<string | null>(null);
  const [requested, setRequested] = useState<Record<string, boolean>>({});

  useEffect(() => setPassed(readPassed()), []);

  const load = useCallback(async () => {
    const get = async (method: "GET" | "POST") => {
      const res = await fetch(`${API_BASE}/kevin-matches`, { method, headers: authJsonHeaders(token) }).catch(() => null);
      return res?.ok ? ((await res.json()) as SpotlightMatch[]) : null;
    };
    const cached = await get("GET");
    if (cached && cached.length) setMatches(cached);
    const fresh = await get("POST");
    setMatches(fresh ?? cached ?? []);
  }, [token]);

  useEffect(() => {
    void load();
  }, [load]);

  const list = useMemo(() => (matches ?? []).filter((m) => !passed.includes(m.id)), [matches, passed]);

  useEffect(() => {
    if (!matches || !onCount) return;
    const weekAgo = Date.now() - 7 * 86400000;
    onCount(matches.filter((m) => new Date(m.generated_at).getTime() >= weekAgo).length);
  }, [matches, onCount]);

  useEffect(() => {
    if (i >= list.length && list.length > 0) setI(0);
  }, [i, list.length]);

  if (matches === null) {
    return <section className="rounded-[18px] border border-[var(--border)] bg-[var(--bg-card)] p-8 text-sm text-[var(--text-muted)]">Kevin is finding your best matches…</section>;
  }
  if (list.length === 0) {
    return (
      <section className="flex flex-col gap-2 rounded-[18px] border border-[var(--border)] bg-[var(--bg-card)] p-8">
        <h2 className="text-lg font-semibold">No picks right now</h2>
        <p className="text-sm text-[var(--text-muted)]">Kevin brings new founders every week. Sharpen your thesis to get better picks.</p>
      </section>
    );
  }

  const m = list[Math.min(i, list.length - 1)];
  const pos = Math.min(i, list.length - 1) + 1;
  const name = m.company_name || m.firm_name || "Unnamed startup";
  const meta = [m.sector, m.stage, m.country].filter(Boolean).join(" · ");
  const isRequested = Boolean(m.intro_requested_at) || requested[m.id];
  const step = (d: number) => {
    setMsg(null);
    setI((x) => (x + d + list.length) % list.length);
  };

  async function requestIntro() {
    setBusy(true);
    setMsg(null);
    const res = await fetch(`${API_BASE}/kevin-matches/${m.id}/request-intro`, { method: "POST", headers: authJsonHeaders(token) }).catch(() => null);
    setBusy(false);
    if (res?.ok) {
      setRequested((r) => ({ ...r, [m.id]: true }));
      onIntroRequested?.();
    } else setMsg((res && (await res.text())) || "Could not request the intro.");
  }

  function pass() {
    const next = [...passed, m.id];
    setPassed(next);
    try {
      localStorage.setItem(PASSED_KEY, JSON.stringify(next.slice(-500)));
    } catch {
      /* private mode: pass for this visit only */
    }
    setMsg(null);
  }

  return (
    <section aria-labelledby="spotlight-title" className="overflow-hidden rounded-[18px] border border-[var(--border)] bg-[var(--bg-card)] shadow-[var(--card-shadow)]">
      <div className="flex items-center justify-between gap-3 border-b border-[var(--border)] px-6 py-4">
        <h2 id="spotlight-title" className="font-mono text-[11px] font-medium uppercase tracking-[0.14em] text-[var(--accent-fg)]">
          Kevin&apos;s pick {pos} of {list.length}
        </h2>
        <div className="flex items-center gap-2">
          <Link href="/investor/matches" className="mr-2 text-[13px] text-[var(--accent-fg)] hover:underline">
            All matches
          </Link>
          <button type="button" aria-label="Previous match" onClick={() => step(-1)} className="flex h-10 w-10 items-center justify-center rounded-[10px] border border-[var(--overlay-12)] text-[var(--text)] hover:bg-[var(--overlay-4)]">
            <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" aria-hidden>
              <path d="M15 6l-6 6 6 6" />
            </svg>
          </button>
          <button type="button" aria-label="Next match" onClick={() => step(1)} className="flex h-10 w-10 items-center justify-center rounded-[10px] border border-[var(--overlay-12)] text-[var(--text)] hover:bg-[var(--overlay-4)]">
            <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" aria-hidden>
              <path d="M9 6l6 6-6 6" />
            </svg>
          </button>
        </div>
      </div>

      <div className="flex flex-col gap-5 p-6 md:p-8">
        <div className="flex flex-wrap items-center gap-4">
          <LogoTile name={name} url={m.logo_url} size={72} />
          <div className="flex min-w-0 flex-1 basis-60 flex-col gap-1">
            <Link href={`${detailBase}/${m.matched_user_id}`} className="text-[26px] font-semibold tracking-tight text-[var(--text)] hover:underline">
              {name}
            </Link>
            {meta && <span className="text-sm text-[var(--text-muted)]">{meta}</span>}
          </div>
          <div className="flex gap-2.5">
            <div className="rounded-xl bg-[var(--good-bg)] px-4 py-2.5 text-center">
              <div className="font-mono text-[22px] text-[var(--good)]">{m.score}%</div>
              <div className="text-[11px] text-[var(--text-muted)]">fit</div>
            </div>
            {m.angel_score != null && (
              <div className="rounded-xl bg-metatron-accent/15 px-4 py-2.5 text-center">
                <div className="font-mono text-[22px] text-[var(--accent-fg)]">{m.angel_score}</div>
                <div className="text-[11px] text-[var(--text-muted)]">Angel Score</div>
              </div>
            )}
          </div>
        </div>

        {m.one_liner && <p className="text-lg leading-relaxed text-[var(--text)]">{m.one_liner}</p>}

        {m.reasoning && (
          <div className="flex flex-col gap-2 rounded-xl bg-metatron-accent/10 px-5 py-4">
            <span className="font-mono text-[10px] uppercase tracking-[0.14em] text-[var(--accent-fg)]">Why it fits your thesis</span>
            <p className="text-[15px] leading-relaxed text-[var(--text)]">{m.reasoning}</p>
          </div>
        )}

        <div className="flex flex-wrap gap-2.5">
          <button
            type="button"
            disabled={busy || isRequested}
            onClick={() => void requestIntro()}
            className="inline-flex min-h-[52px] flex-1 basis-44 items-center justify-center rounded-[14px] bg-metatron-accent px-4 text-[15px] font-semibold text-white hover:bg-metatron-accent-hover disabled:opacity-60"
          >
            {isRequested ? "Intro requested" : "Request intro"}
          </button>
          {m.deck_url && (
            <a href={m.deck_url} target="_blank" rel="noreferrer" className={btn}>
              View deck
            </a>
          )}
          <button type="button" onClick={pass} className="inline-flex min-h-[52px] basis-24 items-center justify-center rounded-[14px] bg-[var(--overlay-4)] px-4 text-[15px] font-medium text-[var(--text-muted)] hover:text-[var(--text)]">
            Pass
          </button>
        </div>
        {msg && <p className="text-sm text-[var(--danger)]">{msg}</p>}
      </div>
    </section>
  );
}
