"use client";

import Link from "next/link";
import { usePathname } from "next/navigation";
import { useEffect, useRef, useState, type ReactNode } from "react";
import {
  IconBell,
  IconBrandWhatsapp,
  IconCircleCheck,
  IconCircleX,
  IconCreditCard,
  IconEye,
  IconLogout,
  IconUserCircle,
  IconUsersPlus,
} from "@tabler/icons-react";

import { getCached } from "@/lib/getCached";
import type { MeResponse } from "@/lib/me";
import { usePaymentsEnabled } from "@/lib/payments";
import { useUpgrade } from "@/components/upgrade/UpgradeProvider";

type Status = { subscription_status: string; subscription_period_end: string | null; cancel_at_period_end: boolean };
type Usage = { messages_today: number; daily_limit: number | null; ai_usage_percent?: number; ai_usage_renews?: string };
type ReceivedIntro = { intro_accepted_at: string | null; intro_passed_at: string | null };
type DeckView = { id: string; viewed_at: string; viewer_email: string | null; viewer_org: string | null };
type Deal = { id: string; direction: string; status: string; updated_at: string; name: string | null };

/** Answers to intros you asked for, shown in the bell for this long. */
const ANSWER_DAYS = 14;

const BELL_SEEN_KEY = "metatron_bell_seen";

function initials(s: string): string {
  return (
    s
      .replace(/[^A-Za-z ]/g, " ")
      .split(/\s+/)
      .filter(Boolean)
      .slice(0, 2)
      .map((w) => w[0]!.toUpperCase())
      .join("") || "·"
  );
}

function ago(iso: string): string {
  const days = Math.floor((Date.now() - new Date(iso).getTime()) / 86400000);
  if (days <= 0) return "Today";
  if (days === 1) return "Yesterday";
  if (days < 30) return `${days} days ago`;
  return new Date(iso).toLocaleDateString();
}

function getJson<T>(token: string, path: string): Promise<T | null> {
  return getCached<T>(path, token);
}

/** Closes a popover on outside click, Escape, and navigation. */
function usePopover() {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  const pathname = usePathname();

  useEffect(() => setOpen(false), [pathname]);
  useEffect(() => {
    if (!open) return;
    function onDown(e: MouseEvent) {
      if (ref.current && !ref.current.contains(e.target as Node)) setOpen(false);
    }
    function onKey(e: KeyboardEvent) {
      if (e.key === "Escape") setOpen(false);
    }
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [open]);

  return { open, setOpen, ref };
}

const panel =
  "fixed inset-x-4 top-[72px] z-[200] flex flex-col md:absolute md:inset-x-auto md:right-0 md:top-[calc(100%+10px)] md:w-[320px] rounded-[var(--radius)] border border-[var(--border)] bg-[var(--bg-card)] py-2 text-[var(--text)] shadow-[0_24px_60px_rgba(0,0,0,0.28),0_2px_8px_rgba(0,0,0,0.12)]";
const row =
  "flex min-h-11 items-center gap-3.5 px-[18px] text-sm text-[var(--text)] transition-colors hover:bg-[var(--overlay-4)] [&>svg]:shrink-0 [&>svg]:text-[var(--text-muted)]";
const divider = <div className="my-1 h-px bg-[var(--border)]" aria-hidden />;

/** Bell: intro requests waiting, answers to intros you asked for, and (founders) recent deck views. */
function NotificationBell({ token, role, base }: { token: string; role: string | null; base: string }) {
  const { open, setOpen, ref } = usePopover();
  const pathname = usePathname();
  const [requests, setRequests] = useState(0);
  const [views, setViews] = useState<DeckView[]>([]);
  const [answers, setAnswers] = useState<Deal[]>([]);
  const [seen, setSeen] = useState(0);

  useEffect(() => {
    try {
      setSeen(Number(localStorage.getItem(BELL_SEEN_KEY)) || 0);
    } catch {
      /* storage blocked */
    }
  }, []);

  useEffect(() => {
    let cancelled = false;
    if (role === "STARTUP" || role === "INVESTOR") {
      void getJson<ReceivedIntro[]>(token, "/kevin-matches/received-intros").then((rows) => {
        if (!cancelled && rows) setRequests(rows.filter((r) => !r.intro_accepted_at && !r.intro_passed_at).length);
      });
      void getJson<Deal[]>(token, "/kevin-matches/deals").then((rows) => {
        if (!cancelled && rows) {
          const since = Date.now() - ANSWER_DAYS * 86_400_000;
          setAnswers(
            rows
              .filter(
                (d) =>
                  d.direction === "sent" &&
                  (d.status === "connected" || d.status === "declined") &&
                  new Date(d.updated_at).getTime() > since,
              )
              .slice(0, 5),
          );
        }
      });
    }
    if (role === "STARTUP") {
      void getJson<DeckView[]>(token, "/deck-views/mine").then((rows) => {
        if (!cancelled && rows) setViews(rows.slice(0, 5));
      });
    }
    return () => {
      cancelled = true;
    };
  }, [token, role, pathname]);

  const newViews = views.filter((v) => new Date(v.viewed_at).getTime() > seen).length;
  const newAnswers = answers.filter((a) => new Date(a.updated_at).getTime() > seen).length;
  const count = requests + newAnswers + newViews;

  function toggle() {
    // Opening the bell marks answers and deck views as seen; intro requests stay until answered.
    if (!open && newViews + newAnswers > 0) {
      const now = Date.now();
      setSeen(now);
      try {
        localStorage.setItem(BELL_SEEN_KEY, String(now));
      } catch {
        /* storage blocked */
      }
    }
    setOpen(!open);
  }

  const items: ReactNode[] = [];
  if (requests > 0) {
    items.push(
      <Link key="requests" href={`${base}#requests`} className={`${row} py-2.5`}>
        <IconUsersPlus size={19} stroke={1.7} />
        <span className="flex-1">
          {requests} intro request{requests === 1 ? "" : "s"} waiting for you
        </span>
      </Link>,
    );
  }
  for (const a of answers) {
    const accepted = a.status === "connected";
    items.push(
      <Link key={`answer-${a.id}`} href={base} className={`${row} py-2.5`}>
        {accepted ? <IconCircleCheck size={19} stroke={1.7} /> : <IconCircleX size={19} stroke={1.7} />}
        <span className="flex min-w-0 flex-1 flex-col">
          <span className="line-clamp-2 leading-snug">
            {a.name || "Someone"} {accepted ? "accepted your intro" : "passed on your intro"}
          </span>
          <span className="text-xs text-[var(--text-muted)]">{ago(a.updated_at)}</span>
        </span>
      </Link>,
    );
  }
  for (const v of views) {
    items.push(
      <Link key={v.id} href="/startup" className={`${row} py-2.5`}>
        <IconEye size={19} stroke={1.7} />
        <span className="flex min-w-0 flex-1 flex-col">
          <span className="truncate">{v.viewer_org || v.viewer_email || "Someone"} viewed your deck</span>
          <span className="text-xs text-[var(--text-muted)]">{ago(v.viewed_at)}</span>
        </span>
      </Link>,
    );
  }

  return (
    <div ref={ref} className="relative">
      <button
        type="button"
        onClick={toggle}
        aria-haspopup="true"
        aria-expanded={open}
        aria-label={count > 0 ? `Notifications, ${count} new` : "Notifications"}
        className="relative flex h-9 w-9 items-center justify-center rounded-full text-[var(--text-muted)] transition-colors hover:bg-[var(--overlay-4)] hover:text-[var(--text)]"
      >
        <IconBell size={19} stroke={1.5} />
        {count > 0 && (
          <span className="absolute right-0.5 top-0.5 flex h-[18px] min-w-[18px] items-center justify-center rounded-full bg-metatron-accent px-1 text-[10px] font-semibold text-white">
            {count > 9 ? "9+" : count}
          </span>
        )}
      </button>
      {open && (
        <div className={panel}>
          <span className="px-[18px] pb-1.5 pt-2 font-mono text-[10px] uppercase tracking-[0.14em] text-[var(--text-muted)]">
            Notifications
          </span>
          {items.length > 0 ? items : <p className="px-[18px] py-3 text-sm text-[var(--text-muted)]">Nothing new right now.</p>}
        </div>
      )}
    </div>
  );
}

/**
 * Top-right account area for logged-in users: notification bell plus an
 * initials circle that opens the account menu (plan, Kevin usage, settings
 * links, dark mode, log out). Replaces the sidebar account card.
 */
export default function AccountMenu({
  token,
  role,
  me,
  themePref,
  onChooseTheme,
  onLogout,
}: {
  token: string;
  role: string | null;
  me: MeResponse | null;
  themePref: "dark" | "light" | "system";
  onChooseTheme: (pref: "dark" | "light" | "system") => void;
  onLogout: () => void;
}) {
  const { open, setOpen, ref } = usePopover();
  const { openUpgrade } = useUpgrade();
  const [status, setStatus] = useState<Status | null>(null);
  const [usage, setUsage] = useState<Usage | null>(null);
  const [photoBroken, setPhotoBroken] = useState(false);

  const base = role === "INVESTOR" ? "/investor" : role === "INTERMEDIARY" ? "/connector" : "/startup";
  const roleLabel = role === "INVESTOR" ? "Investor" : role === "INTERMEDIARY" ? "Connector" : "Founder";

  // Refresh plan and usage each time the menu opens.
  useEffect(() => {
    if (!open) return;
    let cancelled = false;
    void getJson<Status>(token, "/subscriptions/status").then((s) => !cancelled && setStatus(s));
    void getJson<Usage>(token, "/kevin/usage").then((u) => !cancelled && setUsage(u));
    return () => {
      cancelled = true;
    };
  }, [open, token]);

  const name = me ? [me.first_name, me.last_name].filter(Boolean).join(" ").trim() || me.email : "";
  const tier = me?.is_pro ? "Pro" : me?.is_basic ? "Basic" : "Free";
  const paymentsEnabled = usePaymentsEnabled();
  // While paid plans are off, Free users get no upgrade link; paid users can still manage.
  const planLink = tier === "Pro" || (!paymentsEnabled && tier === "Basic") ? "Manage" : paymentsEnabled ? "Upgrade" : null;
  const end = status?.subscription_period_end ? new Date(status.subscription_period_end) : null;
  const periodEnd =
    end && tier !== "Free" && end.getTime() > Date.now()
      ? end.toLocaleDateString(undefined, { day: "numeric", month: "short" })
      : null;
  const planLine = periodEnd ? `${tier} plan · ${status?.cancel_at_period_end ? "ends" : "renews"} ${periodEnd}` : `${tier} plan`;
  const channel = me?.whatsapp_number ? "WhatsApp" : me?.telegram_id ? "Telegram" : null;
  // Basic/Pro: share of this month's AI budget; Free: messages today.
  const aiPct = usage?.ai_usage_percent;
  const pct =
    aiPct !== undefined
      ? aiPct
      : usage?.daily_limit
        ? Math.min(100, Math.round((usage.messages_today / usage.daily_limit) * 100))
        : 0;

  return (
    <div className="flex items-center gap-1.5">
      <NotificationBell token={token} role={role} base={base} />
      <div ref={ref} className="relative">
        <button
          type="button"
          onClick={() => setOpen((o) => !o)}
          aria-haspopup="true"
          aria-expanded={open}
          aria-label="Account menu"
          title={me ? `${name} · ${roleLabel} · ${tier}` : undefined}
          className={`flex h-9 w-9 items-center justify-center rounded-full border border-[var(--border)] bg-[var(--overlay-6)] text-[12px] font-medium tracking-wide text-[var(--text)] transition-colors hover:border-[var(--overlay-12)] ${open ? "border-[var(--overlay-12)] bg-[var(--overlay-8)]" : ""}`}
        >
          {me?.photo_url && !photoBroken ? (
            // eslint-disable-next-line @next/next/no-img-element
            <img src={me.photo_url} alt="" onError={() => setPhotoBroken(true)} className="h-9 w-9 rounded-full object-cover" />
          ) : me ? (
            initials(name)
          ) : (
            ""
          )}
        </button>

        {open && (
          <div className={panel}>
            <div className="flex flex-col gap-1 px-[18px] pb-3 pt-3">
              <span className="truncate font-serif text-[24px] leading-tight">{name}</span>
              {me && name !== me.email && <span className="truncate text-xs text-[var(--text-muted)]">{me.email}</span>}
              <span className="font-mono text-[10px] uppercase tracking-[0.14em] text-[var(--text-muted)]">{roleLabel}</span>
            </div>

            <div className="mx-3 mb-2.5 mt-1 flex flex-col gap-3 rounded-xl bg-[var(--feature)] p-4">
              <div className="flex items-center justify-between gap-3">
                <span className="font-mono text-[10px] uppercase tracking-[0.12em] text-[var(--text-muted)]">
                  {planLine}
                </span>
                {planLink === "Upgrade" ? (
                  <button
                    type="button"
                    onClick={() => {
                      setOpen(false);
                      openUpgrade();
                    }}
                    className="text-xs font-semibold text-[var(--accent-fg)] hover:underline"
                  >
                    Upgrade
                  </button>
                ) : (
                  planLink && (
                    <Link href={`${base}/settings/subscription`} className="text-xs font-semibold text-[var(--accent-fg)] hover:underline">
                      {planLink}
                    </Link>
                  )
                )}
              </div>
              {usage && (
                <div className="flex flex-col gap-1.5">
                  <div className="flex justify-between text-[13px]">
                    <span>{aiPct !== undefined ? "Kevin usage this month" : "Kevin messages today"}</span>
                    <span className="text-[var(--text-muted)]">
                      {aiPct !== undefined
                        ? `${aiPct}%`
                        : usage.daily_limit
                          ? `${usage.messages_today} of ${usage.daily_limit}`
                          : `${usage.messages_today}`}
                    </span>
                  </div>
                  {(aiPct !== undefined || usage.daily_limit) && (
                    <div className="h-1.5 rounded-full bg-[var(--overlay-12)]">
                      <div className="h-1.5 rounded-full bg-metatron-accent" style={{ width: `${Math.max(pct, 2)}%` }} />
                    </div>
                  )}
                </div>
              )}
            </div>

            {divider}
            <Link href={`${base}/settings`} className={row}>
              <IconUserCircle size={19} stroke={1.7} />
              Account &amp; security
            </Link>
            <Link href={`${base}/settings/subscription`} className={row}>
              <IconCreditCard size={19} stroke={1.7} />
              Billing &amp; invoices
            </Link>
            <Link href={`${base}/settings?tab=notifications`} className={row}>
              <IconBell size={19} stroke={1.7} />
              Notifications
            </Link>
            <Link href={`${base}/kevin`} className={row}>
              <IconBrandWhatsapp size={19} stroke={1.7} />
              <span className="flex-1">Kevin on your phone</span>
              {channel ? (
                <span className="inline-flex items-center gap-1.5 text-xs text-[var(--good)]">
                  <span className="h-[7px] w-[7px] rounded-full bg-[var(--good)]" aria-hidden />
                  {channel}
                </span>
              ) : (
                <span className="text-xs text-[var(--text-muted)]">Set up</span>
              )}
            </Link>

            {divider}
            <div className="flex items-center justify-between gap-3 px-[18px] py-2">
              <span className="text-sm">Theme</span>
              <div role="radiogroup" aria-label="Theme" className="flex rounded-full border border-[var(--border)] p-0.5">
                {(["light", "dark", "system"] as const).map((t) => (
                  <button
                    key={t}
                    type="button"
                    role="radio"
                    aria-checked={themePref === t}
                    onClick={() => onChooseTheme(t)}
                    className={`h-8 rounded-full px-3 text-xs capitalize transition-colors ${themePref === t ? "bg-[var(--overlay-8)] font-medium text-[var(--text)]" : "text-[var(--text-muted)] hover:text-[var(--text)]"}`}
                  >
                    {t}
                  </button>
                ))}
              </div>
            </div>

            {divider}
            <button type="button" onClick={onLogout} className={`${row} w-full text-left text-[var(--text-muted)] hover:text-[var(--text)]`}>
              <IconLogout size={19} stroke={1.7} />
              Log out
            </button>
          </div>
        )}
      </div>
    </div>
  );
}
