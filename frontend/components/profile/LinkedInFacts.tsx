"use client";

import { useEffect, useState } from "react";
import { API_BASE, authHeaders } from "@/lib/api";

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
  company_url: string | null;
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
      className={`h-10 w-10 shrink-0 object-cover ${round ? "rounded-full" : "rounded-[10px] border border-[var(--border)] bg-white"}`}
    />
  );
}

/** What metatron found on LinkedIn for this account. Read-only; hidden when empty. */
export function LinkedInFacts({ token }: { token: string | null }) {
  const [d, setD] = useState<Data | null>(null);
  useEffect(() => {
    if (!token) return;
    fetch(`${API_BASE}/linkedin/me`, { headers: authHeaders(token) })
      .then((r) => (r.ok ? r.json() : null))
      .then(setD)
      .catch(() => setD(null));
  }, [token]);

  const c = d?.company;
  const p = d?.person;
  if (!c && !p) return null;
  const facts = [c?.industry, c?.size?.replace(" employees", " staff"), c?.founded ? `Founded ${c.founded}` : null, c?.hq].filter(Boolean);
  const past = (p?.roles ?? []).filter((r) => r.to).slice(0, 3);

  return (
    <section className="flex flex-col gap-3 rounded-[var(--radius)] border border-[var(--border)] bg-[var(--bg-card)] p-5">
      <div className="flex items-center justify-between">
        <span className="font-mono text-[11px] uppercase tracking-[0.14em] text-[var(--text-muted)]">From LinkedIn</span>
        {d?.company_url && (
          <a href={d.company_url} target="_blank" rel="noreferrer" className="text-sm text-[var(--accent-fg)] hover:underline">
            Company page ↗
          </a>
        )}
      </div>
      {(p?.headline || p?.photo) && (
        <div className="flex items-center gap-3">
          {p?.photo && <Img src={p.photo} round />}
          <div className="flex min-w-0 flex-col">
            {p?.name && <span className="text-sm font-medium">{p.name}</span>}
            {p?.headline && <span className="text-sm text-[var(--text-muted)]">{p.headline}</span>}
          </div>
        </div>
      )}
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
      {c && (
        <div className="flex flex-col gap-1.5">
          <div className="flex items-center gap-3">
            {c.logo && <Img src={c.logo} />}
            {c.name && <span className="text-sm font-medium">{c.name}</span>}
          </div>
          {facts.length > 0 && <span className="text-sm text-[var(--text-muted)]">{facts.join(" · ")}</span>}
          {c.description && <p className="line-clamp-3 text-sm leading-relaxed text-[var(--text-muted)]">{c.description}</p>}
        </div>
      )}
    </section>
  );
}
