"use client";

// "Fill from website": Kevin reads the site and suggests profile fields. Nothing
// is saved here: Use copies a value into the form, the page's Save stores it.
// Basic and Pro only; on Free the backend says so and we show the upgrade button.

import { useState } from "react";
import { UpgradeButton } from "@/components/upgrade/UpgradeProvider";
import { API_BASE, authJsonHeaders } from "@/lib/api";

export type FoundValue = string | number | string[];

type Props = {
  token: string;
  /** "/profile/website-fill" or "/investor-profile/website-fill" */
  endpoint: string;
  website: string;
  /** Field key → label, in display order. */
  labels: Record<string, string>;
  /** Current form values, to hide suggestions that change nothing. */
  current: Record<string, FoundValue | null | undefined>;
  /** Shows a value the way the form does (e.g. country code → name). */
  format?: (key: string, value: FoundValue) => string;
  onUse: (key: string, value: FoundValue) => void;
};

const btn =
  "inline-flex min-h-9 items-center justify-center rounded-[10px] border border-[var(--border)] px-3 text-[13px] font-medium text-[var(--text)] hover:bg-[var(--overlay-4)] disabled:opacity-50";
const btnPrimary =
  "inline-flex min-h-9 items-center justify-center rounded-[10px] bg-metatron-accent px-3 text-[13px] font-semibold text-white hover:bg-metatron-accent-hover disabled:opacity-50";

function same(a: FoundValue | null | undefined, b: FoundValue): boolean {
  if (a == null || a === "") return false;
  if (Array.isArray(a) && Array.isArray(b)) return a.length === b.length && a.every((x) => b.includes(x));
  return String(a).trim().toLowerCase() === String(b).trim().toLowerCase();
}

function show(v: FoundValue): string {
  if (Array.isArray(v)) return v.join(", ");
  if (typeof v === "number") return `$${v.toLocaleString("en-US")}`;
  return v;
}

export default function WebsiteFill({ token, endpoint, website, labels, current, format, onUse }: Props) {
  const [busy, setBusy] = useState(false);
  const [found, setFound] = useState<Record<string, FoundValue> | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [upgrade, setUpgrade] = useState(false);

  async function read() {
    setBusy(true);
    setError(null);
    setUpgrade(false);
    setFound(null);
    try {
      const res = await fetch(`${API_BASE}${endpoint}`, {
        method: "POST",
        headers: authJsonHeaders(token),
        body: JSON.stringify({ website }),
      });
      if (!res.ok) {
        setUpgrade(res.status === 402);
        setError((await res.text()) || "Kevin couldn't read that website.");
        return;
      }
      const d = (await res.json()) as { found: Record<string, FoundValue> };
      setFound(d.found);
    } catch {
      setError("Kevin couldn't read that website.");
    } finally {
      setBusy(false);
    }
  }

  const rows = found ? Object.keys(labels).filter((k) => found[k] != null && !same(current[k], found[k])) : [];

  function use(key: string) {
    if (!found) return;
    onUse(key, found[key]);
    setFound((f) => {
      if (!f) return f;
      const next = { ...f };
      delete next[key];
      return next;
    });
  }

  function skip(key: string) {
    setFound((f) => {
      if (!f) return f;
      const next = { ...f };
      delete next[key];
      return next;
    });
  }

  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center gap-2.5">
        <button type="button" className={btn} disabled={busy || !website.trim()} onClick={() => void read()}>
          {busy ? "Kevin is reading your website…" : "Fill from website"}
        </button>
        {error && <span className="text-[13px] text-[var(--warn)]">{error}</span>}
        {upgrade && <UpgradeButton className="text-[13px] font-semibold text-[var(--accent-fg)] hover:underline">Upgrade</UpgradeButton>}
      </div>

      {found && (
        <div className="flex flex-col gap-2 rounded-[10px] bg-metatron-accent/[0.07] p-3">
          <div className="flex items-center justify-between gap-2">
            <span className="font-mono text-[11px] uppercase tracking-[0.14em] text-[var(--accent-fg)]">Kevin found this</span>
            {rows.length > 1 && (
              <button type="button" className={btnPrimary} onClick={() => rows.forEach((k) => use(k))}>
                Use all
              </button>
            )}
          </div>
          {rows.length === 0 ? (
            <span className="text-sm text-[var(--text-muted)]">Nothing new: your profile already says what the website does.</span>
          ) : (
            rows.map((k) => (
              <div key={k} className="flex flex-wrap items-start justify-between gap-2 border-t border-[var(--border)] pt-2">
                <div className="flex min-w-0 flex-1 basis-64 flex-col gap-0.5">
                  <span className="text-[13px] font-semibold">{labels[k]}</span>
                  <span className="text-sm text-[var(--text-muted)]">{format ? format(k, found[k]) : show(found[k])}</span>
                </div>
                <div className="flex gap-2">
                  <button type="button" className={btn} onClick={() => skip(k)}>
                    Skip
                  </button>
                  <button type="button" className={btnPrimary} onClick={() => use(k)}>
                    Use
                  </button>
                </div>
              </div>
            ))
          )}
          {rows.length > 0 && <span className="text-xs text-[var(--text-muted)]">Check it, then save your profile.</span>}
        </div>
      )}
    </div>
  );
}
