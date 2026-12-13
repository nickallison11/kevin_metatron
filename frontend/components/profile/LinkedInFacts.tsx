"use client";

import { useCallback, useEffect, useState } from "react";
import { API_BASE, authHeaders, authJsonHeaders } from "@/lib/api";
import { InlineEdit } from "@/components/profile/InlineEdit";
import { LogoImg } from "@/components/LogoImg";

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
  if (!round) {
    return <LogoImg src={src} onError={() => setBroken(true)} className="h-10 w-10 shrink-0 rounded-[10px] border border-[var(--border)] object-contain" />;
  }
  return (
    // eslint-disable-next-line @next/next/no-img-element
    <img src={src} alt="" onError={() => setBroken(true)} className="h-10 w-10 shrink-0 rounded-full object-cover" />
  );
}

/**
 * What metatron found on LinkedIn, with the user's own edits on top. The
 * name changes the account name. The company name is edited in the page
 * heading only; `companyName` keeps this card in step with it.
 */
export function LinkedInFacts({
  token,
  companyName,
  hideTagline = false,
  bare = false,
  personOnly = false,
}: {
  /** No card or title: the content sits inside another section. */
  bare?: boolean;
  /** Only the person (the page shows the company elsewhere). */
  personOnly?: boolean;
  token: string | null;
  companyName?: string | null;
  /** The page already shows the company tagline (under the name). */
  hideTagline?: boolean;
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
  if (!p && (personOnly || !c)) return null;
  const facts = [c?.industry, c?.size?.replace(" employees", " staff"), c?.founded ? `Founded ${c.founded}` : null, c?.hq].filter(Boolean);
  const past = (p?.roles ?? []).filter((r) => r.to).slice(0, 3);

  return (
    <section className={bare ? "flex flex-col gap-4" : "flex flex-col gap-4 rounded-[var(--radius)] border border-[var(--border)] bg-[var(--bg-card)] p-6 shadow-[var(--card-shadow)]"}>
      {!bare && <h2 className="text-[17px] font-semibold tracking-tight">From LinkedIn</h2>}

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
                <InlineEdit value={d?.name} href={d?.person_url} placeholder="Your name" className="text-sm font-medium" onSave={(v) => update({ name: v })} />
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

      {c && !personOnly && (
        <div className={`flex items-start gap-3 ${p ? "border-t border-[var(--border)] pt-4" : ""}`}>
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
              {d?.company_url ? (
                <a href={d.company_url} target="_blank" rel="noreferrer" className="text-sm font-medium hover:underline">
                  {companyName ?? d?.company_name}
                </a>
              ) : (
                <span className="text-sm font-medium">{companyName ?? d?.company_name}</span>
              )}

            </div>
            {d?.company_tagline && !hideTagline && <p className="text-sm text-[var(--text-muted)]">{d.company_tagline}</p>}
            {facts.length > 0 && <span className="mt-1 text-sm text-[var(--text-muted)]">{facts.join(" · ")}</span>}
          </div>
        </div>
      )}
    </section>
  );
}
