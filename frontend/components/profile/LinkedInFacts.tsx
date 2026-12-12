"use client";

import { useCallback, useEffect, useState } from "react";
import { API_BASE, authHeaders, authJsonHeaders } from "@/lib/api";
import { InlineEdit } from "@/components/profile/InlineEdit";

type Role = { title: string; company: string; from?: string | null; to?: string | null };
type Data = {
  person: { name?: string | null; headline?: string | null; photo?: string | null; roles: Role[] } | null;
  company: {
    name?: string | null;
    description?: string | null;
    industry?: string | null;
    size?: string | null;
    founded?: number | null;
    hq?: string | null;
    logo?: string | null;
  } | null;
  person_url: string | null;
  company_url: string | null;
  /** The user's own values where set, LinkedIn's otherwise. */
  name: string | null;
  headline: string | null;
  company_name: string | null;
  company_tagline: string | null;
};

const year = (s?: string | null) => s?.split(/\s+/).pop();

/** LinkedIn image links can expire: hide instead of showing a broken image. */
function Img({ src, round }: { src: string; round?: boolean }) {
  const [broken, setBroken] = useState(false);
  if (broken) return null;
  return (
    // eslint-disable-next-line @next/next/no-img-element
    <img
      src={src}
      alt=""
      onError={() => setBroken(true)}
      className={`h-10 w-10 shrink-0 object-cover ${round ? "rounded-full" : "rounded-[10px] border border-[var(--border)]"}`}
    />
  );
}

/**
 * What metatron found on LinkedIn, with the user's own edits on top. The
 * name changes the account name; the company name is the profile's
 * (`companyName` / `onRenameCompany` keep it in step with the page heading).
 */
export function LinkedInFacts({
  token,
  companyName,
  onRenameCompany,
}: {
  token: string | null;
  companyName?: string | null;
  onRenameCompany?: (name: string) => Promise<string | null>;
}) {
  const [d, setD] = useState<Data | null>(null);
  useEffect(() => {
    if (!token) return;
    fetch(`${API_BASE}/linkedin/me`, { headers: authHeaders(token) })
      .then((r) => (r.ok ? r.json() : null))
      .then(setD)
      .catch(() => setD(null));
  }, [token]);

  const update = useCallback(
    async (body: Record<string, string>): Promise<string | null> => {
      if (!token) return null;
      const r = await fetch(`${API_BASE}/linkedin/me`, { method: "PUT", headers: authJsonHeaders(token), body: JSON.stringify(body) }).catch(() => null);
      if (!r?.ok) return (r && (await r.text())) || "Could not save.";
      setD((await r.json()) as Data);
      return null;
    },
    [token],
  );

  const c = d?.company;
  const p = d?.person;
  if (!c && !p) return null;
  const facts = [c?.industry, c?.size?.replace(" employees", " staff"), c?.founded ? `Founded ${c.founded}` : null, c?.hq].filter(Boolean);
  const past = (p?.roles ?? []).filter((r) => r.to).slice(0, 3);
  const link = "text-sm text-[var(--accent-fg)] hover:underline";

  return (
    <section className="flex flex-col gap-4 rounded-[var(--radius)] border border-[var(--border)] bg-[var(--bg-card)] p-5">
      <span className="font-mono text-[11px] uppercase tracking-[0.14em] text-[var(--text-muted)]">From LinkedIn</span>

      {p && (
        <div className="flex flex-col gap-2">
          <div className="flex items-start gap-3">
            {p.photo &&
              (d?.person_url ? (
                <a href={d.person_url} target="_blank" rel="noreferrer" title="LinkedIn profile">
                  <Img src={p.photo} round />
                </a>
              ) : (
                <Img src={p.photo} round />
              ))}
            <div className="flex min-w-0 flex-1 flex-col">
              <div className="flex items-center gap-2">
                <InlineEdit value={d?.name} placeholder="Your name" className="text-sm font-medium" onSave={(v) => update({ name: v })} />
                {d?.person_url && (
                  <a href={d.person_url} target="_blank" rel="noreferrer" className={link} aria-label="LinkedIn profile">
                    ↗
                  </a>
                )}
              </div>
              <InlineEdit value={d?.headline} placeholder="Your headline" multiline className="text-sm text-[var(--text-muted)]" onSave={(v) => update({ headline: v })} />
            </div>
          </div>
          {past.length > 0 && (
            <ul className="flex flex-col gap-0.5 text-sm text-[var(--text-muted)]">
              {past.map((r) => (
                <li key={`${r.title}-${r.company}`}>
                  {r.title}, {r.company}
                  {year(r.from) && ` (${year(r.from)}–${year(r.to)})`}
                </li>
              ))}
            </ul>
          )}
        </div>
      )}

      {c && (
        <div className="flex items-start gap-3 border-t border-[var(--border)] pt-4">
          {c.logo &&
            (d?.company_url ? (
              <a href={d.company_url} target="_blank" rel="noreferrer" title="Company page">
                <Img src={c.logo} />
              </a>
            ) : (
              <Img src={c.logo} />
            ))}
          <div className="flex min-w-0 flex-1 flex-col">
            <div className="flex items-center gap-2">
              {onRenameCompany ? (
                <InlineEdit
                  value={companyName ?? d?.company_name}
                  placeholder="Company name"
                  className="text-sm font-medium"
                  onSave={async (v) => {
                    const e = await onRenameCompany(v);
                    if (!e) setD((x) => (x ? { ...x, company_name: v } : x));
                    return e;
                  }}
                />
              ) : (
                <span className="text-sm font-medium">{companyName ?? d?.company_name}</span>
              )}
              {d?.company_url && (
                <a href={d.company_url} target="_blank" rel="noreferrer" className={link} aria-label="Company page">
                  ↗
                </a>
              )}
            </div>
            <InlineEdit value={d?.company_tagline} placeholder="Company tagline" multiline className="text-sm text-[var(--text-muted)]" onSave={(v) => update({ company_tagline: v })} />
            {facts.length > 0 && <span className="mt-1 text-sm text-[var(--text-muted)]">{facts.join(" · ")}</span>}
          </div>
        </div>
      )}
    </section>
  );
}
