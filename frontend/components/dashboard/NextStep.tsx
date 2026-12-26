"use client";

import Link from "next/link";
import { btnPrimary, card, eyebrow } from "@/components/startup/dashboardStyles";
import { KEVIN_TELEGRAM, KEVIN_WHATSAPP } from "@/lib/kevinChannels";
import type { MeResponse } from "@/lib/me";

/** `GET /next-step`: the server picks the step, for the website and the apps. */
export type Step = {
  kind: string;
  title: string;
  detail: string | null;
  action: { to: "match" | "edit" | "kevin" | "profile" | "matches"; value: string | null; label: string } | null;
  status: { text: string; ok: boolean }[];
};

/** "Next step from Kevin": the one thing to do now. */
export function NextStep({ step, me, base, onMatch }: { step: Step; me: MeResponse | null; base: "/startup" | "/investor"; onMatch: (id: string) => void }) {
  const a = step.action;
  const text = encodeURIComponent(a?.value ?? "");
  // Kevin is reached on the app they connected; without one, on the page that connects it.
  const chat = !me?.channel_connected_at ? null : me.whatsapp_number ? `${KEVIN_WHATSAPP}?text=${text}` : me.telegram_id ? `${KEVIN_TELEGRAM}?text=${text}` : null;
  const href = {
    match: "",
    edit: `${base}/profile?edit=${text}`,
    kevin: `${base}/kevin`,
    profile: `${base}/profile`,
    matches: base === "/startup" ? "/startup/investors?mine=1" : "/investor/startups?mine=1",
  };
  return (
    <section className={`${card} border-transparent bg-[var(--feature)]`}>
      <span className={`${eyebrow} text-[var(--accent-fg)]`}>Next step from Kevin</span>
      <span className="text-xl font-semibold">{step.title}</span>
      {step.detail && <span className="text-sm text-[var(--text-muted)]">{step.detail}</span>}
      {a && (
        <div>
          {a.to === "match" ? (
            <button type="button" onClick={() => a.value && onMatch(a.value)} className={btnPrimary}>
              {a.label}
            </button>
          ) : a.to === "kevin" && chat ? (
            <a href={chat} target="_blank" rel="noreferrer" className={btnPrimary}>
              {a.label}
            </a>
          ) : (
            <Link href={href[a.to]} className={btnPrimary}>
              {a.label}
            </Link>
          )}
        </div>
      )}
      {step.status.length > 0 && (
        <span className="text-[13px] text-[var(--text-muted)]">
          {step.status.map((s, i) => (
            <span key={s.text}>
              {i > 0 && " · "}
              <span className={s.ok ? "text-[var(--good)]" : "text-[var(--warn)]"}>{s.text}</span>
            </span>
          ))}
        </span>
      )}
    </section>
  );
}
