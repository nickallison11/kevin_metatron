// What Kevin confirmed about a company, what is only their word, and what
// their website doesn't say. On the match card and on people's own profile.

import type { ReactNode } from "react";

export type Line = { text: string; source?: string | null; url?: string | null };

export type Checks = {
  checked: Line[];
  /** "Founder says", "Investor says" or "Listed as". */
  says_label: string;
  says: Line[];
  not_found: string[];
  checked_at: string | null;
};

const day = (iso: string) => new Date(iso).toLocaleDateString("en-GB", { day: "numeric", month: "short", year: "numeric" });

const ICONS = {
  check: <path d="M5 12.5l4.5 4.5L19 7.5" />,
  says: <path d="M5 6h14v9H11l-4 3.5V15H5z" />,
  missing: <path d="M6 12h12" />,
};

export function StateIcon({ kind, className = "" }: { kind: keyof typeof ICONS; className?: string }) {
  return (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden className={`shrink-0 ${className}`}>
      {ICONS[kind]}
    </svg>
  );
}

function List({ title, note, icon, tone, lines }: { title: string; note?: string; icon: keyof typeof ICONS; tone: string; lines: Line[] }) {
  if (lines.length === 0) return null;
  return (
    <section className="flex flex-col gap-2">
      <h3 className="flex flex-wrap items-baseline justify-between gap-x-3 text-[13px] font-semibold">
        {title}
        {note && <span className="text-xs font-normal text-[var(--text-muted)]">{note}</span>}
      </h3>
      <ul className="flex flex-col gap-1.5">
        {lines.map((l, i) => (
          <li key={i} className="flex items-start gap-2.5 text-sm leading-relaxed">
            <StateIcon kind={icon} className={`mt-[3px] ${tone}`} />
            <span className={`min-w-0 [overflow-wrap:anywhere] ${icon === "missing" ? "text-[var(--text-muted)]" : ""}`}>
              {l.text}
              {l.source && (
                <span className="text-[var(--text-muted)]">
                  {" · "}
                  {l.url ? (
                    <a href={l.url} target="_blank" rel="noreferrer nofollow" className="underline decoration-[var(--overlay-12)] underline-offset-2 hover:text-[var(--text)]">
                      {l.source}
                    </a>
                  ) : (
                    l.source
                  )}
                </span>
              )}
            </span>
          </li>
        ))}
      </ul>
    </section>
  );
}

/** `own`: on the profile of the company itself, under its own title. */
export function CheckLists({ checks, empty, own = false }: { checks: Checks; empty?: ReactNode; own?: boolean }) {
  return (
    <div className="flex flex-col gap-5">
      {checks.checked.length > 0 ? (
        <List title={own ? "Confirmed" : "Checked by Kevin"} note={checks.checked_at ? day(checks.checked_at) : undefined} icon="check" tone="text-[var(--accent-fg)]" lines={checks.checked} />
      ) : (
        empty
      )}
      <List title={checks.says_label} icon="says" tone="text-[var(--text-muted)]" lines={checks.says} />
      <List title={own ? "Not on your website" : "Not on their website"} icon="missing" tone="text-[var(--text-muted)]" lines={checks.not_found.map((text) => ({ text }))} />
    </div>
  );
}
