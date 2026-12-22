"use client";

// Intro page for someone not on metatron (2026-12-14). The buttons in Kevin's
// email open it: answer with no account, then claim the profile.

import { Suspense, use, useCallback, useEffect, useState } from "react";
import Link from "next/link";
import { useSearchParams } from "next/navigation";
import { API_BASE } from "@/lib/api";
import { countryName, stageName } from "@/components/browse/BrowseViews";
import { CLAIM_ERROR_KEY, CLAIM_KEY } from "@/lib/claim";
import MetatronLoader from "@/components/MetatronLoader";
import { webHref } from "@/lib/webAddress";

type Intro = {
  status: "open" | "accepted" | "declined";
  from: {
    kind: "startup" | "investor";
    name: string;
    about?: string | null;
    stage?: string | null;
    sector?: string | null;
    website?: string | null;
    country?: string | null;
    page?: string | null;
    email?: string;
  };
  why: string | null;
  /** The requester wrote the message themselves. */
  own_contact?: boolean;
  you: { role: "founder" | "investor"; name: string; company: string | null };
  claimed: boolean;
  claim: { expired: boolean; domain: string | null };
};

const button = "inline-flex min-h-11 items-center justify-center rounded-xl px-5 text-sm font-semibold";

function IntroPage({ token }: { token: string }) {
  const params = useSearchParams();
  const asked = params.get("answer");
  const [data, setData] = useState<Intro | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  // Sent back here when a claim was refused (wrong email, already claimed).
  const [refused, setRefused] = useState<string | null>(null);
  useEffect(() => {
    if (params.get("claim") !== "refused") return;
    setRefused(sessionStorage.getItem(CLAIM_ERROR_KEY));
    sessionStorage.removeItem(CLAIM_ERROR_KEY);
  }, [params]);

  useEffect(() => {
    fetch(`${API_BASE}/outside-intro/${token}`)
      .then(async (r) => (r.ok ? setData(await r.json()) : setError((await r.text()) || "This link isn't valid.")))
      .catch(() => setError("Couldn't load this intro. Please try again."));
  }, [token]);

  const send = useCallback(
    async (answer: "meet" | "pass") => {
      setBusy(true);
      setError(null);
      const r = await fetch(`${API_BASE}/outside-intro/${token}/answer`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ answer }),
      }).catch(() => null);
      setBusy(false);
      if (r?.ok) setData(await r.json());
      else setError((await r?.text()) || "That didn't work. Please try again.");
    },
    [token],
  );

  if (error && !data) return <p className="text-sm text-[var(--text-muted)]">{error}</p>;
  if (!data) return <MetatronLoader />;

  const f = data.from;
  const facts = [f.stage && stageName(f.stage), f.sector, f.country && countryName(f.country)].filter(Boolean).join(" · ");
  const claimHref = `/auth/signup?claim=${encodeURIComponent(token)}`;

  return (
    <div className="flex flex-col gap-5">
      <div className="rounded-[var(--radius)] border border-[var(--border)] bg-[var(--bg-card)] p-6 shadow-[var(--card-shadow)]">
        <p className="font-mono text-[11px] uppercase tracking-[0.14em] text-[var(--text-muted)]">
          {f.kind === "startup" ? "A founder would like to meet" : "An investor would like to meet"}
        </p>
        <h1 className="mt-2 text-[24px] font-semibold tracking-tight">{f.name}</h1>
        {facts && <p className="mt-1 text-sm text-[var(--text-muted)]">{facts}</p>}
        {f.about && <p className="mt-3 text-[15px] leading-relaxed text-[var(--text-muted)]">{f.about}</p>}
        <div className="mt-3 flex flex-wrap gap-3 text-sm">
          {f.website && (
            <a href={webHref(f.website)} target="_blank" rel="noreferrer" className="text-metatron-accent hover:underline">
              Website
            </a>
          )}
          {f.page && (
            <Link href={f.page} className="text-metatron-accent hover:underline">
              Profile on metatron
            </Link>
          )}
        </div>
        {data.why && (
          <div className="mt-5 border-l-2 border-metatron-accent pl-4">
            <p className="font-mono text-[11px] uppercase tracking-[0.12em] text-[var(--text-muted)]">{data.own_contact ? "Their message" : "Why Kevin made this match"}</p>
            <p className="mt-1.5 whitespace-pre-line text-[15px] leading-relaxed">{data.why}</p>
          </div>
        )}
      </div>

      {data.status === "open" && (
        <div className="flex flex-col gap-3">
          {asked === "pass" ? (
            <p className="text-sm text-[var(--text-muted)]">Pass on this intro?</p>
          ) : (
            <p className="text-sm text-[var(--text-muted)]">Say yes and you&apos;ll both get each other&apos;s email.</p>
          )}
          <div className="flex flex-wrap gap-2.5">
            {/* The email's "Not for us" lands here with ?answer=pass: that
                answer gets the primary button. */}
            {(asked === "pass" ? (["pass", "meet"] as const) : (["meet", "pass"] as const)).map((a, i) => (
              <button
                key={a}
                type="button"
                disabled={busy}
                onClick={() => void send(a)}
                className={`${button} ${
                  i === 0
                    ? "bg-metatron-accent text-white hover:bg-metatron-accent-hover"
                    : "border border-[var(--overlay-12)] text-[var(--text)] hover:bg-[var(--overlay-4)]"
                } disabled:opacity-60`}
              >
                {a === "meet" ? "I\u2019d like to meet" : "Not for us"}
              </button>
            ))}
          </div>
        </div>
      )}

      {data.status === "accepted" && (
        <div className="rounded-[var(--radius)] border border-[var(--border)] bg-[var(--bg-card)] p-5 text-[15px]">
          <p className="font-semibold text-[var(--good)]">Intro accepted</p>
          {f.email && (
            <p className="mt-1.5">
              Reach {f.name} at{" "}
              <a href={`mailto:${f.email}`} className="text-metatron-accent hover:underline">
                {f.email}
              </a>
              . They have your email too.
            </p>
          )}
        </div>
      )}

      {data.status === "declined" && <p className="text-sm text-[var(--text-muted)]">You passed on this intro. We&apos;ve let them know.</p>}

      {error && <p className="text-sm text-[var(--danger)]">{error}</p>}

      {!data.claimed && !data.claim.expired && (
        <div className="rounded-[var(--radius)] border border-metatron-accent/35 bg-[var(--bg-card)] p-5">
          <p className="font-semibold">Claim {data.you.company || data.you.name} on metatron</p>
          {data.claim.domain && <p className="mt-1 text-sm text-[var(--text-muted)]">Use your @{data.claim.domain} email.</p>}
          {refused && <p className="mt-2 text-sm text-[var(--danger)]">{refused}</p>}
          <Link href={claimHref} className={`${button} mt-3 bg-metatron-accent text-white hover:bg-metatron-accent-hover`}>
            Claim profile
          </Link>
          <p className="mt-3 text-sm text-[var(--text-muted)]">
            Already on metatron?{" "}
            <Link href="/login" onClick={() => sessionStorage.setItem(CLAIM_KEY, token)} className="text-metatron-accent hover:underline">
              Sign in
            </Link>
          </p>
        </div>
      )}
      {refused && (data.claimed || data.claim.expired) && <p className="text-sm text-[var(--danger)]">{refused}</p>}
    </div>
  );
}

export default function IntroRoute({ params }: { params: Promise<{ token: string }> }) {
  const { token } = use(params);
  return (
    <main className="min-h-screen bg-[var(--bg)] text-[var(--text)]">
      <div className="mx-auto flex max-w-xl flex-col gap-5 px-5 py-5 sm:py-8">
        <header className="flex items-center gap-2.5 border-b border-[var(--border)] pb-3">
          {/* eslint-disable-next-line @next/next/no-img-element */}
          <img src="https://metatron.id/metatron-logo.png" alt="metatron" className="h-[42px] w-auto" />
          <span className="ml-auto text-sm text-[var(--text-muted)]">Intro from Kevin</span>
        </header>
        <Suspense fallback={null}>
          <IntroPage token={token} />
        </Suspense>
      </div>
    </main>
  );
}
