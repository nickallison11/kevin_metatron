"use client";

import Link from "next/link";
import { useRouter, useSearchParams } from "next/navigation";
import { Suspense, useEffect, useState } from "react";
import { dashboardPathForToken } from "@/lib/auth";
import { apiFetch } from "@/lib/api";
import { AUTH_CHANGED_EVENT, getAccessToken } from "@/lib/tokenStore";
import SignupFlow, { type SignupRole } from "@/components/onboarding/SignupFlow";
import MetatronLoader from "@/components/MetatronLoader";

type Role = "founder" | "investor" | "connector";

// Connector hidden on the landing page and sign-up role choice until the connector offer is finalised.
const HIDDEN_LANDING_ROLES: Role[] = ["connector"];

const ROLES: {
  id: Role;
  label: string;
  tagline: string;
  description: string;
  features: string[];
  cta: string;
}[] = [
  {
    id: "founder",
    label: "FOUNDER",
    tagline: "Raise capital with AI on your side",
    description:
      "Kevin analyses your pitch, scores your investor readiness, and matches you with aligned investors — then sends warm introductions on your behalf.",
    features: [
      "Angel Score — AI-powered investor readiness assessment",
      "Pitch deck hosting — One link for investors, on every plan",
      "Kevin AI matching — Matched to investors by stage, sector and thesis",
      "Warm introductions — Kevin facilitates intros on your behalf. You click the button, so you have control over the intro.",
      "Kevin on WhatsApp, Telegram or your own AI — Ask Kevin anything about your raise",
    ],
    cta: "Get started as a Founder",
  },
  {
    id: "connector",
    label: "CONNECTOR",
    tagline: "Grow your network's impact",
    description:
      "Import your contact network and let Kevin identify introduction opportunities — tracking every connection you facilitate.",
    features: [
      "Network management — Import and manage your contact network",
      "Intro facilitation — Connect founders with investors in your network",
      "Referral tracking — Track every introduction you've made",
      "metatron connect — Earn credits for enriching founder–investor connections",
    ],
    cta: "Get started as a Connector",
  },
  {
    id: "investor",
    label: "INVESTOR",
    tagline: "Kevin brings founders to you",
    description:
      "Instead of wading through inbound, Kevin curates a deal flow of founders aligned with your thesis — with transparent reasoning for every match.",
    features: [
      "Curated deal flow — Kevin-matched founders, not raw inbound",
      "Match reasoning — See exactly why Kevin surfaced each founder",
      "Pitch deck access — View decks directly in the platform",
      "Intro requests — Accept or decline founder introduction requests",
    ],
    cta: "Get started as an Investor",
  },
];

const HOW_IT_WORKS = [
  {
    step: "01",
    title: "Build your profile",
    desc: "Founders add their pitch data, deck, and company details. Investors set their thesis. Connectors import their network.",
  },
  {
    step: "02",
    title: "Kevin analyses your data",
    desc: "Kevin uses AI to understand thesis alignment, stage fit, sector overlap, and founder readiness — building a match score for every pairing.",
  },
  {
    step: "03",
    title: "Warm introductions",
    desc: "Kevin sends introductions with his reasoning to both parties — via email, Telegram, or WhatsApp — so first contact is always warm and relevant.",
  },
];

// ─── Main landing page ────────────────────────────────────────────────────────

/**
 * Signed-in visitors go to their dashboard: the landing page's sign-up buttons
 * don't apply to them. `check` looks at the session now (an expired access
 * token is renewed first); `watch` looks again when the session changes in this
 * tab or another. Don't watch during sign-up: it saves a token before it is
 * done, and does its own redirect.
 */
function useGoToDashboard({ check, watch }: { check: boolean; watch: boolean }) {
  const router = useRouter();
  useEffect(() => {
    let cancelled = false;
    let checking = false;
    async function goIfSignedIn() {
      // Renewing the token fires AUTH_CHANGED_EVENT; `checking` stops a loop.
      if (checking || !getAccessToken()) return;
      checking = true;
      try {
        const res = await apiFetch("/auth/me");
        const token = getAccessToken();
        if (res.ok && token && !cancelled) router.replace(dashboardPathForToken(token));
      } catch {
        /* offline: stay here, the next session change checks again */
      } finally {
        checking = false;
      }
    }
    const onStorage = (e: StorageEvent) => {
      if (e.key === "metatron_token") void goIfSignedIn();
    };
    const onAuthChanged = () => void goIfSignedIn();
    if (check) void goIfSignedIn();
    if (watch) {
      window.addEventListener("storage", onStorage);
      window.addEventListener(AUTH_CHANGED_EVENT, onAuthChanged);
    }
    return () => {
      cancelled = true;
      window.removeEventListener("storage", onStorage);
      window.removeEventListener(AUTH_CHANGED_EVENT, onAuthChanged);
    };
  }, [router, check, watch]);
}

function LandingPage({ startOpen, referralCode }: { startOpen: boolean; referralCode: string | null }) {
  const [activeRole, setActiveRole] = useState<Role | null>(null);
  // `?start=1` (e.g. from metatron.id) opens sign-up straight away.
  const [signup, setSignup] = useState<{ role: SignupRole | null } | null>(startOpen ? { role: null } : null);
  const signupOpen = signup !== null;
  useGoToDashboard({ check: !signupOpen || startOpen, watch: !signupOpen });

  function startOnboarding(role: Role) {
    setSignup({ role: role === "investor" ? "investor" : "founder" });
  }

  return (
    <div className="relative">
      <div
        className="pointer-events-none absolute inset-0 -z-10 opacity-90"
        style={{
          background:
            "radial-gradient(ellipse 80% 40% at 50% calc(8% + 250px), rgba(var(--accent-rgb),0.22), transparent 60%)",
        }}
      />
      {/* ── Hero ─────────────────────────────────────────────────────────── */}
      <section className="mx-auto max-w-3xl px-5 pt-24 text-center">
        <h1 className="text-[32px] font-bold leading-tight tracking-tight text-[var(--text)] md:text-[48px]">
          Meet Kevin, your AI dealmaker for founders and investors.
        </h1>
        <button
          type="button"
          onClick={() => setSignup({ role: null })}
          className="mt-8 inline-flex min-h-[52px] w-full items-center justify-center rounded-[14px] bg-metatron-accent px-8 text-base font-semibold text-white transition-colors hover:bg-metatron-accent-hover sm:w-auto"
        >
          Get started free
        </button>
        <p className="mt-4 text-sm text-[var(--text-muted)]">
          Already have an account?{" "}
          <Link href="/login" className="font-semibold text-[var(--text)] hover:text-metatron-accent">
            Sign in
          </Link>
        </p>
      </section>

      {signup && (
        <SignupFlow
          key={signup.role ?? "any"}
          initialRole={signup.role}
          referralCode={referralCode}
          onClose={() => setSignup(null)}
        />
      )}

      {/* ── Role sections ────────────────────────────────────────────────── */}
      <section id="roles" className="mx-auto max-w-5xl px-5 pt-20 pb-24">
        <p className="mb-2 text-center font-mono text-[10px] uppercase tracking-[4px] text-[var(--text-muted)]">
          Built for every participant
        </p>
        <h2 className="mb-12 text-center text-[28px] font-bold text-[var(--text)] md:text-[36px]">
          What Kevin does for you
        </h2>

        <div className="flex flex-col gap-4">
          {ROLES.filter((r) => !HIDDEN_LANDING_ROLES.includes(r.id)).map((r) => {
            const isOpen = activeRole === r.id;
            return (
              <div
                key={r.id}
                className="rounded-[16px] transition-all duration-300"
                style={{
                  background: "var(--bg-card)",
                  border: isOpen
                    ? "1px solid rgba(var(--accent-rgb),0.4)"
                    : "1px solid var(--border)",
                  boxShadow: isOpen ? "0 0 40px rgba(var(--accent-rgb),0.1)" : "none",
                }}
              >
                {/* Card header */}
                <button
                  type="button"
                  onClick={() => setActiveRole(isOpen ? null : r.id)}
                  className="flex w-full items-center justify-between px-6 py-5 text-left"
                >
                  <div>
                    <p className="mb-1 font-mono text-[10px] uppercase tracking-[3px] text-metatron-accent">
                      {r.label}
                    </p>
                    <p className="text-[18px] font-semibold text-[var(--text)]">
                      {r.tagline}
                    </p>
                  </div>
                  <span
                    className="ml-4 shrink-0 text-lg text-metatron-accent transition-transform duration-200"
                    style={{ transform: isOpen ? "rotate(45deg)" : "none" }}
                  >
                    +
                  </span>
                </button>

                {/* Expanded content */}
                {isOpen && (
                  <div className="px-6 pb-6">
                    <div className="mb-4 border-t border-[var(--border)]" />
                    <p className="mb-5 text-[15px] leading-relaxed text-[var(--text-muted)]">
                      {r.description}
                    </p>
                    <ul className="mb-6 space-y-2.5">
                      {r.features.map((f) => (
                        <li key={f} className="flex items-start gap-3 text-[14px] text-[var(--text)]">
                          <span className="mt-0.5 shrink-0 font-mono text-[11px] text-metatron-accent">
                            ✦
                          </span>
                          {f}
                        </li>
                      ))}
                    </ul>
                    <button
                      type="button"
                      onClick={() => startOnboarding(r.id)}
                      className="rounded-[12px] bg-metatron-accent px-6 py-2.5 text-sm font-semibold text-white transition-colors hover:bg-metatron-accent-hover"
                    >
                      {r.cta} →
                    </button>
                  </div>
                )}
              </div>
            );
          })}
        </div>
      </section>

      {/* ── How Kevin works ──────────────────────────────────────────────── */}
      <section className="px-5 py-24">
        <div className="mx-auto max-w-5xl">
          <p className="mb-2 text-center font-mono text-[10px] uppercase tracking-[4px] text-[var(--text-muted)]">
            The process
          </p>
          <h2 className="mb-14 text-center text-[28px] font-bold text-[var(--text)] md:text-[36px]">
            How Kevin works
          </h2>
          <div className="grid gap-6 md:grid-cols-3">
            {HOW_IT_WORKS.map((s) => (
              <div
                key={s.step}
                className="rounded-[16px] px-6 py-7"
                style={{
                  background: "var(--bg-card)",
                  border: "1px solid var(--border)",
                }}
              >
                <p className="mb-3 font-mono text-[11px] uppercase tracking-[3px] text-metatron-accent">
                  {s.step}
                </p>
                <h3 className="mb-3 text-[17px] font-semibold text-[var(--text)]">
                  {s.title}
                </h3>
                <p className="text-[14px] leading-relaxed text-[var(--text-muted)]">
                  {s.desc}
                </p>
              </div>
            ))}
          </div>
        </div>
      </section>

      {/* ── Bottom CTA ───────────────────────────────────────────────────── */}
      <section className="px-5 pt-20 pb-[196px] text-center">
        <div className="mx-auto max-w-[560px]">
          <h2 className="mb-4 text-[28px] font-bold text-[var(--text)] md:text-[36px]">
            Ready to connect?
          </h2>
          <p className="mb-8 text-[15px] leading-relaxed text-[var(--text-muted)]">
            Create a free account in a minute, or sign in if you already have one.
          </p>
          <div className="flex flex-col items-center justify-center gap-3 sm:flex-row">
            <button
              type="button"
              onClick={() => setSignup({ role: null })}
              className="inline-flex min-h-12 w-full items-center justify-center rounded-[12px] bg-metatron-accent px-7 text-sm font-semibold text-white transition-colors hover:bg-metatron-accent-hover sm:w-auto"
            >
              Get started free
            </button>
            <Link
              href="/login"
              className="inline-flex min-h-12 w-full items-center justify-center rounded-[12px] border border-[var(--overlay-12)] px-7 text-sm font-semibold text-[var(--text)] transition-colors hover:bg-[var(--overlay-4)] sm:w-auto"
            >
              Sign in
            </Link>
          </div>
        </div>
      </section>

      {/* ── Footer ───────────────────────────────────────────────────────── */}
      <footer className="px-5 py-8">
        <div className="mx-auto flex max-w-5xl items-center justify-center gap-3">
          <img src="/metatron-logo.png" alt="metatron" className="h-[28px] w-auto opacity-70" />
          <p className="text-[12px] text-[var(--text-muted)]">
            © {new Date().getFullYear()} metatron Labs
          </p>
        </div>
        <div className="mt-3 flex flex-wrap items-center justify-center gap-x-4 gap-y-2 text-[12px] text-[var(--text-muted)]">
          <Link href="/terms" className="hover:text-[var(--text)]">
            Terms
          </Link>
          <span className="text-[var(--border)]">·</span>
          <Link href="/privacy" className="hover:text-[var(--text)]">
            Privacy
          </Link>
          <span className="text-[var(--border)]">·</span>
          <a href="https://metatron.id/impressum" className="hover:text-[var(--text)]">
            Impressum
          </a>
          <span className="text-[var(--border)]">·</span>
          <a href="mailto:hello@metatron.id" className="hover:text-[var(--text)]">
            hello@metatron.id
          </a>
        </div>
      </footer>
    </div>
  );
}

// ─── Root export ─────────────────────────────────────────────────────────────

function HomePageContent() {
  const searchParams = useSearchParams();
  const setup = searchParams.get("setup") === "1";
  // `?setup=1`: back from Google, LinkedIn or GitHub with a new account that
  // still needs founder/investor, a mobile number and a channel.
  if (setup) return <SignupFlow oauth onClose={() => {}} />;
  return <LandingPage startOpen={searchParams.get("start") === "1"} referralCode={searchParams.get("ref")?.trim() || null} />;
}

export default function HomeClient() {
  return (
    <Suspense
      fallback={
        <div className="flex min-h-[calc(100vh-72px)] items-center justify-center">
          <MetatronLoader />
        </div>
      }
    >
      <HomePageContent />
    </Suspense>
  );
}
