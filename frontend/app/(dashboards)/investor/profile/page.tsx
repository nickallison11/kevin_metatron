"use client";

import { UpgradeButton } from "@/components/upgrade/UpgradeProvider";
import { FormEvent, useCallback, useEffect, useState, type ReactNode } from "react";
import { API_BASE, authHeaders, authJsonHeaders } from "@/lib/api";
import type { MeResponse } from "@/lib/me";
import { COUNTRIES } from "@/lib/countries";
import { STAGES } from "@/lib/stages";
import { SECTOR_OPTIONS } from "@/lib/sectorOptions";
import { REGIONS } from "@/lib/places";
import { useAuth } from "@/lib/auth";
import InvestorReviewsCard from "@/components/investor/InvestorReviewsCard";
import { LinkedInFacts } from "@/components/profile/LinkedInFacts";
import { ProfileHeading } from "@/components/profile/ProfileHeading";
import { Missing, Pill, ProfileSection, Row, Rows, prose } from "@/components/profile/ProfileSection";
import { InvestorScoreBreakdown, type InvestorScore } from "@/components/investor/InvestorScore";
import WebsiteFill, { type FoundValue } from "@/components/profile/WebsiteFill";
import MetatronLoader from "@/components/MetatronLoader";

type TeamMember = { name: string; role: string; linkedin: string };

type InvestorProfile = {
  firm_name?: string | null;
  bio?: string | null;
  investment_thesis?: string | null;
  sectors?: string[];
  stages?: string[];
  ticket_size_min?: number | null;
  ticket_size_max?: number | null;
  /** The main one: the first of `countries`. */
  country?: string | null;
  /** Every country they are based in, as codes. */
  countries?: string[] | null;
  /** Where they invest: regions and countries by name. */
  geographies?: string[] | null;
  is_accredited?: boolean;
  pass_message_template?: string | null;
  website?: string | null;
  linkedin_url?: string | null;
  investor_score?: InvestorScore | null;
  team_members?: TeamMember[] | null;
};

const input =
  "w-full min-h-11 rounded-[10px] border border-[var(--overlay-12)] bg-[var(--bg)] px-3.5 py-2.5 text-sm text-[var(--text)] outline-none focus:border-metatron-accent disabled:opacity-50";
const btnPrimary =
  "inline-flex min-h-11 items-center justify-center rounded-xl bg-metatron-accent px-5 text-sm font-semibold text-white hover:bg-metatron-accent-hover disabled:opacity-50";

type Sec = "firm" | "thesis" | "bio" | "team" | "focus" | "pass";

const btn =
  "inline-flex items-center justify-center rounded-xl border border-[var(--overlay-12)] text-sm font-medium text-[var(--text)] hover:bg-[var(--overlay-4)] disabled:opacity-50";

function Field({ label, hint, children }: { label: string; hint?: ReactNode; children: ReactNode }) {
  return (
    <label className="flex flex-col gap-1.5 text-[13px] font-semibold">
      <span>{label}</span>
      {children}
      {hint && <span className="text-xs font-normal text-[var(--text-muted)]">{hint}</span>}
    </label>
  );
}

function Chip({ on, onClick, children }: { on: boolean; onClick: () => void; children: ReactNode }) {
  return (
    <button
      type="button"
      aria-pressed={on}
      onClick={onClick}
      className={`min-h-8 rounded-full px-3 text-[13px] ${on ? "bg-metatron-accent/15 font-medium text-[var(--accent-fg)]" : "bg-[var(--overlay-6)] text-[var(--text-muted)] hover:text-[var(--text)]"}`}
    >
      {children}
    </button>
  );
}

export default function InvestorProfilePage() {
  const { token, loading: authLoading } = useAuth("INVESTOR");
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [msg, setMsg] = useState<{ ok: boolean; text: string } | null>(null);
  const [p, setP] = useState<InvestorProfile>({ sectors: [], stages: [], is_accredited: false });
  const [saved, setSaved] = useState<InvestorProfile>({});
  const [logo, setLogo] = useState<{ url: string | null; source: string | null; icon: string | null }>({ url: null, source: null, icon: null });
  const [me, setMe] = useState<MeResponse | null>(null);
  const [canEditTemplate, setCanEditTemplate] = useState(false);
  const [editing, setEditing] = useState<null | Sec>(null);
  const [li, setLi] = useState<{ company_tagline?: string | null; company_url?: string | null } | null>(null);

  const loadLogo = useCallback(async () => {
    if (!token) return;
    const res = await fetch(`${API_BASE}/uploads/logo`, { headers: authHeaders(token) }).catch(() => null);
    if (res?.ok) {
      const d = (await res.json()) as { logo_url?: string | null; logo_source?: string | null; icon_url?: string | null };
      setLogo({ url: d.logo_url ?? null, source: d.logo_source ?? null, icon: d.icon_url ?? null });
    }
  }, [token]);

  // The score also counts the logo, which is saved outside this form.
  const loadScore = useCallback(async () => {
    if (!token) return;
    const res = await fetch(`${API_BASE}/investor-profile`, { headers: authJsonHeaders(token) }).catch(() => null);
    if (res?.ok) {
      const d = (await res.json()) as InvestorProfile;
      setSaved((s) => ({ ...s, investor_score: d.investor_score ?? null }));
    }
  }, [token]);

  useEffect(() => {
    if (!token) return;
    (async () => {
      try {
        const [res, meRes, sub] = await Promise.all([
          fetch(`${API_BASE}/investor-profile`, { headers: authJsonHeaders(token) }),
          fetch(`${API_BASE}/auth/me`, { headers: authHeaders(token) }),
          fetch(`${API_BASE}/subscriptions/status`, { headers: authJsonHeaders(token) }),
        ]);
        if (res.ok) {
          const data = (await res.json()) as InvestorProfile;
          const next = { ...data, sectors: data.sectors ?? [], stages: data.stages ?? [], is_accredited: Boolean(data.is_accredited) };
          setP(next);
          setSaved(next);
        }
        if (meRes.ok) setMe((await meRes.json()) as MeResponse);
        if (sub.ok) {
          const d = (await sub.json()) as { subscription_tier?: string };
          setCanEditTemplate(d.subscription_tier === "basic" || d.subscription_tier === "pro");
        }
      } catch {
        setMsg({ ok: false, text: "Could not load your profile." });
      } finally {
        setLoading(false);
      }
    })();
    void loadLogo();
    void fetch(`${API_BASE}/linkedin/me`, { headers: authHeaders(token) })
      .then((r) => (r.ok ? r.json() : null))
      .then((d) => setLi(d))
      .catch(() => {});
  }, [token, loadLogo]);

  // `?edit=thesis` (the dashboard's next step) opens that part.
  useEffect(() => {
    if (loading) return;
    const url = new URL(window.location.href);
    const edit = url.searchParams.get("edit");
    if (edit !== "thesis" && edit !== "focus") return;
    // Drop it, so a refresh doesn't open the editor again.
    url.searchParams.delete("edit");
    window.history.replaceState(null, "", url);
    setEditing(edit);
  }, [loading]);

  function toggle(key: "sectors" | "stages" | "geographies" | "countries", v: string) {
    setP((prev) => {
      const cur = prev[key] ?? [];
      return { ...prev, [key]: cur.includes(v) ? cur.filter((x) => x !== v) : [...cur, v] };
    });
  }

  async function onSubmit(e: FormEvent) {
    e.preventDefault();
    if (!token) return;
    setSaving(true);
    setMsg(null);
    try {
      const res = await fetch(`${API_BASE}/investor-profile`, {
        method: "PUT",
        headers: authJsonHeaders(token),
        body: JSON.stringify(bodyFrom(p)),
      });
      if (!res.ok) {
        const text = await res.text();
        setMsg({ ok: false, text: res.status === 400 && text ? text : "Could not save your profile. Try again." });
        return;
      }
      const data = (await res.json()) as InvestorProfile;
      const next = { ...data, sectors: data.sectors ?? [], stages: data.stages ?? [], is_accredited: Boolean(data.is_accredited) };
      setP(next);
      setSaved(next);
      setMsg({ ok: true, text: "Saved." });
      setEditing(null);
      void loadScore();
      // Kevin looks for the firm's logo on the website in the background.
      if (next.website && !logo.url)
        window.setTimeout(() => {
          void loadLogo();
          void loadScore();
        }, 6000);
    } catch {
      setMsg({ ok: false, text: "Could not save your profile. Try again." });
    } finally {
      setSaving(false);
    }
  }

  function bodyFrom(p: InvestorProfile) {
    return {
          firm_name: p.firm_name ?? null,
          bio: p.bio ?? null,
          investment_thesis: p.investment_thesis ?? null,
          sectors: (p.sectors?.length ?? 0) > 0 ? p.sectors : null,
          stages: (p.stages?.length ?? 0) > 0 ? p.stages : null,
          ticket_size_min: p.ticket_size_min ?? null,
          ticket_size_max: p.ticket_size_max ?? null,
          country: p.countries?.[0] ?? null,
          countries: p.countries ?? [],
          geographies: p.geographies ?? null,
          is_accredited: p.is_accredited ?? false,
          pass_message_template: p.pass_message_template ?? null,
          website: p.website?.trim() || null,
          linkedin_url: p.linkedin_url?.trim() || null,
          team_members: (p.team_members ?? []).filter((m) => m.name.trim()),
    };
  }

  async function saveTagline(v: string): Promise<string | null> {
    if (!token) return null;
    const res = await fetch(`${API_BASE}/linkedin/me`, {
      method: "PUT",
      headers: authJsonHeaders(token),
      body: JSON.stringify({ company_tagline: v }),
    }).catch(() => null);
    if (!res?.ok) return "Could not save the tagline.";
    setLi((await res.json()) as typeof li);
    return null;
  }

  /** Saves a new firm name from the heading, keeping the saved profile. */
  async function renameFirm(firmName: string): Promise<string | null> {
    if (!token) return null;
    const res = await fetch(`${API_BASE}/investor-profile`, {
      method: "PUT",
      headers: authJsonHeaders(token),
      body: JSON.stringify(bodyFrom({ ...saved, firm_name: firmName })),
    }).catch(() => null);
    if (!res?.ok) return "Could not save the name.";
    const data = (await res.json()) as InvestorProfile;
    const next = { ...data, sectors: data.sectors ?? [], stages: data.stages ?? [], is_accredited: Boolean(data.is_accredited) };
    setSaved(next);
    setP((x) => ({ ...x, firm_name: next.firm_name }));
    return null;
  }

  async function uploadLogo(file: File): Promise<string | null> {
    if (!token) return null;
    const fd = new FormData();
    fd.append("file", file);
    const res = await fetch(`${API_BASE}/uploads/logo`, { method: "POST", headers: authHeaders(token), body: fd }).catch(() => null);
    if (!res?.ok) return (res && (await res.text())) || "Logo upload failed.";
    await loadLogo();
    await loadScore();
    return null;
  }

  /** Square icon for cards, for a wide logo. */
  async function uploadIcon(file: File): Promise<string | null> {
    if (!token) return null;
    const fd = new FormData();
    fd.append("file", file);
    const res = await fetch(`${API_BASE}/uploads/icon`, { method: "POST", headers: authHeaders(token), body: fd }).catch(() => null);
    if (!res?.ok) return (res && (await res.text())) || "Icon upload failed.";
    await loadLogo();
    return null;
  }
  async function removeIcon(): Promise<string | null> {
    if (!token) return null;
    const res = await fetch(`${API_BASE}/uploads/icon`, { method: "DELETE", headers: authHeaders(token) }).catch(() => null);
    if (!res?.ok) return "Could not remove the icon.";
    await loadLogo();
    return null;
  }

  if (authLoading || !token) return null;
  if (loading) {
    return (
      <main className="min-w-0 flex-1 p-6 md:p-10">
        <MetatronLoader />
      </main>
    );
  }

  const name = saved.firm_name?.trim() || "Your firm";
  const score = saved.investor_score;

  const countryName = (c?: string | null) => (c ? (COUNTRIES.find((x) => x.code === c)?.name ?? c) : null);
  const stageLabel = (v: string) =>
    STAGES.find((x) => x.v === v)?.label ?? v.replace(/[-_]+/g, " ").replace(/\b\w/g, (c) => c.toUpperCase()).replace(/^Pre /, "Pre-");
  const money = (n?: number | null) =>
    n == null ? "?" : n >= 1_000_000 ? `$${+(n / 1_000_000).toFixed(1)}M` : n >= 1_000 ? `$${+(n / 1_000).toFixed(0)}k` : `$${n}`;
  const host = (u: string) => u.replace(/^https?:\/\/(www\.)?/, "").replace(/\/$/, "");
  const cheque = saved.ticket_size_min != null || saved.ticket_size_max != null ? `${money(saved.ticket_size_min)} – ${money(saved.ticket_size_max)}` : null;

  const team = saved.team_members ?? [];
  const setMember = (i: number, patch: Partial<TeamMember>) =>
    setP((x) => ({ ...x, team_members: (x.team_members ?? []).map((m, j) => (j === i ? { ...m, ...patch } : m)) }));
  const initials = (n: string) =>
    n
      .split(/\s+/)
      .filter(Boolean)
      .slice(0, 2)
      .map((w) => w[0]!.toUpperCase())
      .join("") || "·";

  const start = (k: Sec) => {
    setP(saved);
    setMsg(null);
    setEditing(k);
  };
  const footer = (
    <div className="flex flex-wrap items-center justify-end gap-2 pt-1">
      {msg && !msg.ok && (
        <span role="status" className="mr-auto text-sm text-[var(--danger)]">
          {msg.text}
        </span>
      )}
      <button
        type="button"
        onClick={() => {
          setP(saved);
          setEditing(null);
          setMsg(null);
        }}
        className={`${btn} min-h-11 px-5`}
      >
        Cancel
      </button>
      <button type="submit" form="investor-profile" disabled={saving} className={btnPrimary}>
        {saving ? "Saving…" : "Save"}
      </button>
    </div>
  );
  const extLink = (url: string) => (
    <a href={url.startsWith("http") ? url : `https://${url}`} target="_blank" rel="noreferrer" className="break-all text-[var(--accent-fg)] hover:underline">
      {host(url)}
    </a>
  );

  return (
    <main className="min-w-0 flex-1">
      <section className="mx-auto flex max-w-5xl flex-col gap-5 p-6 md:p-10">
        <ProfileHeading
          label="Investor Profile"
          name={saved.firm_name}
          placeholder={name}
          logoUrl={logo.url}
          iconUrl={logo.icon}
          onIconUpload={uploadIcon}
          onIconRemove={removeIcon}
          onUpload={uploadLogo}
          onRename={renameFirm}
          sub={li?.company_tagline}
          subPlaceholder="Add a tagline"
          onSubSave={saveTagline}
        />

        {/* Saved by the Save buttons in each section (form="investor-profile"). */}
        <form id="investor-profile" onSubmit={onSubmit} className="hidden" />
        <div className="grid items-start gap-5 md:grid-cols-[minmax(0,1.65fr)_minmax(0,1fr)]">
          {/* Left: what founders read. Right: the facts at a glance. */}
          <div className="flex min-w-0 flex-col gap-5">
            <ProfileSection id="sec-thesis" title="Thesis" editing={editing === "thesis"} onEdit={() => start("thesis")}>
              {editing === "thesis" ? (
                <>
                  <textarea
                    aria-label="Investment thesis"
                    rows={6}
                    autoFocus
                    placeholder="What do you back, and why?"
                    className={`${input} resize-y leading-relaxed`}
                    value={p.investment_thesis ?? ""}
                    onChange={(e) => setP((x) => ({ ...x, investment_thesis: e.target.value }))}
                  />
                  {footer}
                </>
              ) : saved.investment_thesis?.trim() ? (
                <p className={prose}>{saved.investment_thesis}</p>
              ) : (
                <Missing onClick={() => start("thesis")}>Add your thesis</Missing>
              )}
            </ProfileSection>
            <ProfileSection id="sec-bio" title="About you" editing={editing === "bio"} onEdit={() => start("bio")}>
              {editing === "bio" ? (
                <>
                  <textarea
                    aria-label="About you"
                    rows={4}
                    autoFocus
                    placeholder="Who founders would be talking to"
                    className={`${input} resize-y leading-relaxed`}
                    value={p.bio ?? ""}
                    onChange={(e) => setP((x) => ({ ...x, bio: e.target.value }))}
                  />
                  {footer}
                </>
              ) : (
                <>
                  <LinkedInFacts token={token} companyName={saved.firm_name} bare hideTagline />
                  {saved.bio?.trim() ? <p className={prose}>{saved.bio}</p> : <Missing onClick={() => start("bio")}>Add a short bio</Missing>}
                </>
              )}
            </ProfileSection>

            <ProfileSection
              id="sec-team"
              title="Investment team"
              note={team.length ? `${team.length} ${team.length === 1 ? "person" : "people"}` : undefined}
              editing={editing === "team"}
              onEdit={() => start("team")}
            >
              {editing === "team" ? (
                <>
                  <div className="flex flex-col gap-2.5">
                    {(p.team_members ?? []).map((m, i) => (
                      <div key={i} className="grid gap-2 sm:grid-cols-[1fr_1fr_1.2fr_auto]">
                        <input className={input} placeholder="Full name" aria-label={`Member ${i + 1} full name`} value={m.name} onChange={(e) => setMember(i, { name: e.target.value })} />
                        <input className={input} placeholder="Role" aria-label={`Member ${i + 1} role`} value={m.role} onChange={(e) => setMember(i, { role: e.target.value })} />
                        <input className={input} placeholder="LinkedIn URL" aria-label={`Member ${i + 1} LinkedIn`} value={m.linkedin} onChange={(e) => setMember(i, { linkedin: e.target.value })} />
                        <button
                          type="button"
                          aria-label={`Remove member ${i + 1}`}
                          onClick={() => setP((x) => ({ ...x, team_members: (x.team_members ?? []).filter((_, j) => j !== i) }))}
                          className={`${btn} min-h-11 px-4`}
                        >
                          Remove
                        </button>
                      </div>
                    ))}
                    <button
                      type="button"
                      onClick={() => setP((x) => ({ ...x, team_members: [...(x.team_members ?? []), { name: "", role: "", linkedin: "" }] }))}
                      className={`${btn} min-h-10 w-fit px-4`}
                    >
                      + Add member
                    </button>
                  </div>
                  {footer}
                </>
              ) : team.length ? (
                <div className="grid gap-3 [grid-template-columns:repeat(auto-fill,minmax(min(100%,220px),1fr))]">
                  {team.map((m, i) => (
                    <div key={i} className="flex items-center gap-3 rounded-[10px] bg-[var(--overlay-3)] p-3">
                      <span aria-hidden className="flex h-10 w-10 shrink-0 items-center justify-center rounded-full bg-metatron-accent/20 text-sm font-semibold text-[var(--accent-fg)]">
                        {initials(m.name)}
                      </span>
                      <div className="flex min-w-0 flex-1 flex-col">
                        <span className="truncate text-sm font-semibold">{m.name}</span>
                        <span className="truncate text-[13px] text-[var(--text-muted)]">{m.role || "—"}</span>
                      </div>
                      {m.linkedin && (
                        <a href={m.linkedin.startsWith("http") ? m.linkedin : `https://${m.linkedin}`} target="_blank" rel="noreferrer" className="text-xs text-[var(--accent-fg)] hover:underline">
                          LinkedIn
                        </a>
                      )}
                    </div>
                  ))}
                </div>
              ) : (
                <Missing
                  onClick={() => {
                    start("team");
                    setP((x) => ({ ...x, team_members: [{ name: "", role: "", linkedin: "" }] }));
                  }}
                >
                  Add your team
                </Missing>
              )}
            </ProfileSection>
            <ProfileSection id="sec-pass" title="Pass message" note="Sent when you decline" editing={editing === "pass"} onEdit={canEditTemplate ? () => start("pass") : undefined}>
              {editing === "pass" ? (
                <>
                  <textarea
                    aria-label="Pass message"
                    rows={5}
                    autoFocus
                    className={`${input} resize-y leading-relaxed`}
                    placeholder={`Thank you for sharing {company} with us. After careful review, this isn't the right fit for our current portfolio focus. We wish you the very best with your raise.\n\n— {firm}`}
                    value={p.pass_message_template ?? ""}
                    onChange={(e) => setP((x) => ({ ...x, pass_message_template: e.target.value }))}
                  />
                  <span className="text-xs text-[var(--text-muted)]">
                    <code className="font-mono">{"{company}"}</code> and <code className="font-mono">{"{firm}"}</code> are filled in for you.
                  </span>
                  {footer}
                </>
              ) : saved.pass_message_template?.trim() ? (
                <p className={prose}>{saved.pass_message_template}</p>
              ) : canEditTemplate ? (
                <div className="flex flex-wrap items-center gap-x-4 gap-y-1">
                  <span className="text-sm text-[var(--text-muted)]">Standard message</span>
                  <Missing onClick={() => start("pass")}>Write your own</Missing>
                </div>
              ) : (
                <div className="flex flex-wrap items-center justify-between gap-3">
                  <span className="text-sm text-[var(--text-muted)]">Standard message. Write your own on Basic or Pro.</span>
                  <UpgradeButton className={`${btn} min-h-9 px-3.5`}>Upgrade</UpgradeButton>
                </div>
              )}
            </ProfileSection>
          {me?.id && (
            <div id="reviews" className="scroll-mt-6">
              <InvestorReviewsCard token={token} userId={me.id} />
            </div>
          )}
          </div>
          <div className="flex min-w-0 flex-col gap-5">
          {score && (
            <section className="flex flex-col gap-4 rounded-[var(--radius)] border border-[var(--border)] bg-[var(--bg-card)] p-5 md:p-6 shadow-[var(--card-shadow)]">
              <div className="flex flex-wrap items-center gap-4">
                <span className="flex h-14 w-14 shrink-0 items-center justify-center rounded-full border-4 border-metatron-accent text-lg font-bold">{score.score}</span>
                <div className="flex min-w-0 flex-1 flex-col gap-0.5">
                  <h2 className="text-[17px] font-semibold tracking-tight">Investor Score</h2>
                  <span className={`text-sm ${score.score >= 100 ? "text-[var(--good)]" : "text-[var(--text-muted)]"}`}>{score.score >= 100 ? "Complete" : "Founders see this next to your name"}</span>
                </div>
              </div>
              <InvestorScoreBreakdown score={score} own />
            </section>
          )}
            <ProfileSection id="sec-focus" title="What you invest in" editing={editing === "focus"} onEdit={() => start("focus")}>
              {editing === "focus" ? (
                <>
                  <fieldset className="flex flex-col gap-2">
                    <legend className="mb-2 text-[13px] font-semibold">Stages</legend>
                    <div className="flex flex-wrap gap-2">
                      {STAGES.map((st) => (
                        <Chip key={st.v} on={(p.stages ?? []).includes(st.v)} onClick={() => toggle("stages", st.v)}>
                          {st.label}
                        </Chip>
                      ))}
                    </div>
                  </fieldset>
                  <fieldset className="flex flex-col gap-2">
                    <legend className="mb-2 text-[13px] font-semibold">Sectors</legend>
                    <div className="flex flex-wrap gap-2">
                      {SECTOR_OPTIONS.map((st) => (
                        <Chip key={st} on={(p.sectors ?? []).includes(st)} onClick={() => toggle("sectors", st)}>
                          {st}
                        </Chip>
                      ))}
                    </div>
                  </fieldset>
                  <fieldset className="flex flex-col gap-2">
                    <legend className="mb-2 text-[13px] font-semibold">Where do you invest?</legend>
                    <div className="flex flex-wrap gap-2">
                      {[...REGIONS, ...(p.geographies ?? []).filter((g) => !(REGIONS as readonly string[]).includes(g))].map((g) => (
                        <Chip key={g} on={(p.geographies ?? []).includes(g)} onClick={() => toggle("geographies", g)}>
                          {g}
                        </Chip>
                      ))}
                    </div>
                    <select
                      aria-label="Add a country you invest in"
                      className={`${input} mt-1`}
                      value=""
                      onChange={(e) => e.target.value && !(p.geographies ?? []).includes(e.target.value) && toggle("geographies", e.target.value)}
                    >
                      <option value="">Add a country…</option>
                      {COUNTRIES.map((c) => (
                        <option key={c.code} value={c.name}>
                          {c.name}
                        </option>
                      ))}
                    </select>
                  </fieldset>
                  <div className="grid gap-4">
                    <Field label="Cheque from (USD)">
                      <input className={input} type="number" min={0} value={p.ticket_size_min ?? ""} onChange={(e) => setP((x) => ({ ...x, ticket_size_min: e.target.value ? Number(e.target.value) : null }))} />
                    </Field>
                    <Field label="Cheque up to (USD)">
                      <input className={input} type="number" min={0} value={p.ticket_size_max ?? ""} onChange={(e) => setP((x) => ({ ...x, ticket_size_max: e.target.value ? Number(e.target.value) : null }))} />
                    </Field>
                  </div>
                  <fieldset className="flex flex-col gap-2">
                    <legend className="mb-2 text-[13px] font-semibold">Based in</legend>
                    {(p.countries ?? []).length > 0 && (
                      <div className="flex flex-wrap gap-2">
                        {(p.countries ?? []).map((c) => (
                          <Chip key={c} on onClick={() => toggle("countries", c)}>
                            {countryName(c)}
                          </Chip>
                        ))}
                      </div>
                    )}
                    <select
                      aria-label="Add a country you are based in"
                      className={input}
                      value=""
                      onChange={(e) => e.target.value && !(p.countries ?? []).includes(e.target.value) && toggle("countries", e.target.value)}
                    >
                      <option value="">Add a country…</option>
                      {COUNTRIES.map((c) => (
                        <option key={c.code} value={c.code}>
                          {c.name}
                        </option>
                      ))}
                    </select>
                  </fieldset>
                  {footer}
                </>
              ) : (
                <Rows>
                  <Row stacked label="Stages">
                    {(saved.stages ?? []).length ? (
                      <div className="flex flex-wrap gap-1.5">
                        {(saved.stages ?? []).map((x) => (
                          <Pill key={x} accent>
                            {stageLabel(x)}
                          </Pill>
                        ))}
                      </div>
                    ) : (
                      <Missing onClick={() => start("focus")} />
                    )}
                  </Row>
                  <Row stacked label="Sectors">
                    {(saved.sectors ?? []).length ? (
                      <div className="flex flex-wrap gap-1.5">
                        {(saved.sectors ?? []).map((x) => (
                          <Pill key={x}>{x}</Pill>
                        ))}
                      </div>
                    ) : (
                      <Missing onClick={() => start("focus")} />
                    )}
                  </Row>
                  <Row stacked label="Where you invest">
                    {(saved.geographies ?? []).length ? (
                      <div className="flex flex-wrap gap-1.5">
                        {(saved.geographies ?? []).map((x) => (
                          <Pill key={x}>{x}</Pill>
                        ))}
                      </div>
                    ) : (
                      <Missing onClick={() => start("focus")} />
                    )}
                  </Row>
                  <div className="grid grid-cols-2 gap-2 pt-3">
                    {[
                      ["Cheque size", cheque],
                      ["Based in", (saved.countries ?? []).map(countryName).join(", ")],
                    ].map(([l, v]) => (
                      <div key={l} className="flex flex-col gap-0.5 rounded-[10px] bg-[var(--overlay-4)] px-3.5 py-2.5">
                        <span className="text-xs text-[var(--text-muted)]">{l}</span>
                        {v ? <span className="text-[15px] font-semibold">{v}</span> : <Missing onClick={() => start("focus")} />}
                      </div>
                    ))}
                  </div>
                </Rows>
              )}
            </ProfileSection>
            <ProfileSection id="sec-firm" title="Firm details" editing={editing === "firm"} onEdit={() => start("firm")}>
              {editing === "firm" ? (
                <>
                  <div className="grid gap-4">
                    <Field label="Website">
                      <input className={input} type="text" inputMode="url" autoCapitalize="none" autoCorrect="off" spellCheck={false} placeholder="yourfirm.com" value={p.website ?? ""} onChange={(e) => setP((x) => ({ ...x, website: e.target.value }))} />
                    </Field>
                    <Field label="Your LinkedIn">
                      <input className={input} type="text" inputMode="url" autoCapitalize="none" autoCorrect="off" spellCheck={false} placeholder="linkedin.com/in/you" value={p.linkedin_url ?? ""} onChange={(e) => setP((x) => ({ ...x, linkedin_url: e.target.value }))} />
                    </Field>
                  </div>
                  <WebsiteFill
                    token={token}
                    endpoint="/investor-profile/website-fill"
                    website={p.website ?? ""}
                    labels={{
                      firm_name: "Firm name",
                      investment_thesis: "Investment thesis",
                      bio: "About you",
                      sectors: "Sectors",
                      stages: "Stages",
                      ticket_size_min: "Cheque size from",
                      ticket_size_max: "Cheque size up to",
                      country: "Country",
                    }}
                    current={{
                      firm_name: p.firm_name,
                      investment_thesis: p.investment_thesis,
                      bio: p.bio,
                      sectors: p.sectors,
                      stages: p.stages,
                      ticket_size_min: p.ticket_size_min,
                      ticket_size_max: p.ticket_size_max,
                      country: p.countries?.[0],
                    }}
                    format={(k, v: FoundValue) =>
                      k === "country"
                        ? (COUNTRIES.find((c) => c.code === v)?.name ?? String(v))
                        : k === "stages" && Array.isArray(v)
                          ? v.map((x) => STAGES.find((st) => st.v === x)?.label ?? x).join(", ")
                          : Array.isArray(v)
                            ? v.join(", ")
                            : typeof v === "number"
                              ? `$${v.toLocaleString("en-US")}`
                              : String(v)
                    }
                    onUse={(k, v) =>
                      setP((x) => (k === "country" ? { ...x, countries: [...new Set([...(x.countries ?? []), String(v)])] } : { ...x, [k]: v }))
                    }
                  />
                  <label className="flex items-center gap-2.5 text-sm">
                    <input type="checkbox" checked={p.is_accredited ?? false} onChange={(e) => setP((x) => ({ ...x, is_accredited: e.target.checked }))} className="h-4 w-4 accent-[var(--accent)]" />
                    I confirm I am an accredited investor (jurisdiction-dependent)
                  </label>
                  {footer}
                </>
              ) : (
                <Rows>
                  <Row stacked label="Website">{saved.website ? extLink(saved.website) : <Missing onClick={() => start("firm")} />}</Row>
                  <Row stacked label="LinkedIn">{saved.linkedin_url ? extLink(saved.linkedin_url) : <Missing onClick={() => start("firm")} />}</Row>
                  <Row stacked label="Accredited investor">
                    <span className="font-medium">{saved.is_accredited ? "Yes" : "No"}</span>
                  </Row>
                </Rows>
              )}
            </ProfileSection>
          </div>
        </div>
      </section>
    </main>
  );
}
