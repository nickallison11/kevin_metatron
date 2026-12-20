"use client";

import { getCached } from "@/lib/getCached";
import Link from "next/link";
import { useEffect, useState, type ComponentType, type ReactNode } from "react";
import { IconBrandWhatsapp, IconLayoutSidebarLeftCollapse, IconLayoutSidebarLeftExpand, IconShieldLock } from "@tabler/icons-react";
import { getAccessToken } from "@/lib/tokenStore";
import { usePaymentsEnabled } from "@/lib/payments";
import { useUpgrade } from "@/components/upgrade/UpgradeProvider";

type IconComponent = ComponentType<{ size?: number | string; stroke?: number | string }>;

/**
 * Shared layout shell for the three role dashboards (Startup/Investor/
 * Connector). Each role's Shell builds its own grouped nav (and keeps its
 * own lock/paywall logic); this component owns the sidebar's rendering and
 * its expanded/collapsed state (the account menu is in the top bar). Collapsing only
 * changes the sidebar's own width and whether labels are shown.
 */
type BaseItem = {
  key: string;
  label: string;
  icon: IconComponent;
  /** Count shown as a pill, e.g. intro requests waiting. Hidden when 0. */
  badge?: number;
  /** Also mark active on sub-routes (e.g. /startup/investors/<id>). */
  matchPrefix?: boolean;
};
export type ChromeNavItem =
  | (BaseItem & { href: string; kind: "link" })
  | (BaseItem & { href: string; kind: "tease-link" })
  | (BaseItem & { kind: "locked"; onClick: () => void });

export type ChromeNavGroup = { title: string; items: ChromeNavItem[] };

function isActive(item: ChromeNavItem, pathname: string): boolean {
  if (item.kind === "locked") return false;
  if (pathname === item.href) return true;
  return Boolean(item.matchPrefix) && pathname.startsWith(item.href + "/");
}

function Badge({ n, floating }: { n: number; floating?: boolean }) {
  return (
    <span
      className={
        floating
          ? "absolute -right-1 -top-1 flex h-4 min-w-4 items-center justify-center rounded-full bg-metatron-accent px-1 text-[10px] font-semibold text-white"
          : "ml-auto flex h-5 min-w-5 items-center justify-center rounded-full bg-metatron-accent px-1.5 text-[11px] font-semibold text-white"
      }
    >
      {n}
    </span>
  );
}

function NavRow({
  item,
  active,
  expanded,
}: {
  item: ChromeNavItem;
  active: boolean;
  expanded: boolean;
}) {
  const Icon = item.icon;
  const lockedDot = (item.kind === "tease-link" || item.kind === "locked") && (
    <span
      className={
        expanded
          ? "ml-auto h-1.5 w-1.5 shrink-0 rounded-full bg-metatron-accent"
          : "absolute -right-0.5 -top-0.5 h-2 w-2 rounded-full bg-metatron-accent"
      }
      aria-hidden
    />
  );
  const badge = item.badge && item.badge > 0 ? <Badge n={item.badge} floating={!expanded} /> : null;
  // Active: a slim accent bar on the left edge, ivory text, no filled box.
  const base = expanded
    ? "relative flex h-11 w-full items-center gap-3 rounded-[10px] pl-4 pr-3 text-left text-[15px] font-medium transition-colors"
    : "relative flex h-11 w-11 items-center justify-center rounded-[10px] transition-colors";
  const activeCls = expanded
    ? "text-[var(--text)] [&>svg]:text-[var(--accent-fg)] before:absolute before:left-0 before:top-2.5 before:bottom-2.5 before:w-[2px] before:rounded-full before:bg-metatron-accent"
    : "bg-[var(--overlay-6)] text-[var(--text)] [&>svg]:text-[var(--accent-fg)]";
  const inactiveCls = "text-[var(--text-muted)] hover:bg-[var(--overlay-4)] hover:text-[var(--text)]";

  if (item.kind === "locked") {
    return (
      <button
        type="button"
        onClick={item.onClick}
        title={expanded ? undefined : `${item.label} — Upgrade`}
        aria-label={expanded ? `${item.label} (upgrade required)` : `${item.label} (locked, upgrade required)`}
        className={`${base} ${inactiveCls} cursor-pointer opacity-60`}
      >
        <Icon size={18} stroke={1.5} />
        {expanded && item.label}
        {lockedDot}
      </button>
    );
  }

  return (
    <Link
      href={item.href}
      title={expanded ? undefined : item.kind === "tease-link" ? `${item.label} — Upgrade` : item.label}
      aria-label={expanded ? undefined : item.label}
      aria-current={active ? "page" : undefined}
      className={`${base} ${active ? activeCls : inactiveCls}`}
    >
      <Icon size={18} stroke={1.5} />
      {expanded && item.label}
      {badge}
      {!badge && lockedDot}
    </Link>
  );
}

function MobileLink({ item, active }: { item: ChromeNavItem; active: boolean }) {
  if (item.kind === "locked") {
    return (
      <button
        type="button"
        onClick={item.onClick}
        className="shrink-0 cursor-pointer rounded-lg border border-metatron-accent/30 px-3 py-1.5 text-xs text-metatron-accent opacity-50"
      >
        {item.label} · Upgrade
      </button>
    );
  }
  return (
    <Link
      href={item.href}
      aria-current={active ? "page" : undefined}
      className={
        active
          ? "shrink-0 rounded-lg bg-metatron-accent/15 px-3 py-1.5 text-xs font-semibold text-[var(--text)]"
          : item.kind === "tease-link"
            ? "shrink-0 rounded-lg border border-metatron-accent/30 px-3 py-1.5 text-xs text-metatron-accent"
            : "shrink-0 rounded-lg border border-[var(--border)] px-3 py-1.5 text-xs text-[var(--text-muted)]"
      }
    >
      {item.label}
      {item.kind === "tease-link" ? " · Upgrade" : ""}
      {item.badge ? ` · ${item.badge}` : ""}
    </Link>
  );
}

type SidebarMe = {
  is_admin?: boolean;
  is_pro?: boolean;
  is_basic?: boolean;
  whatsapp_number?: string | null;
  telegram_id?: string | number | null;
};

export default function DashboardChrome({
  roleLabel,
  pathname,
  groups: roleGroups,
  children,
}: {
  roleLabel: string;
  pathname: string;
  groups: ChromeNavGroup[];
  children: ReactNode;
}) {
  const [expanded, setExpanded] = useState(true);
  const [me, setMe] = useState<SidebarMe | null>(null);
  const isAdmin = Boolean(me?.is_admin);
  const paymentsEnabled = usePaymentsEnabled();
  const { openUpgrade } = useUpgrade();
  const base = "/" + (pathname.split("/")[1] || "startup");

  // Admins get Admin as the first item, before Dashboard (sidebar and phone tabs).
  // The same record drives the plan card at the bottom.
  useEffect(() => {
    const token = getAccessToken();
    if (!token) return;
    void getCached<SidebarMe>("/auth/me", token).then((m) => setMe(m));
  }, []);
  const tier = me?.is_pro ? "Pro" : me?.is_basic ? "Basic" : "Free";
  const channel = me?.whatsapp_number ? "WhatsApp" : me?.telegram_id ? "Telegram" : null;

  const groups: ChromeNavGroup[] =
    isAdmin && roleGroups.length > 0
      ? [
          {
            ...roleGroups[0]!,
            items: [{ key: "/admin/users", href: "/admin/users", label: "Admin", icon: IconShieldLock, kind: "link" }, ...roleGroups[0]!.items],
          },
          ...roleGroups.slice(1),
        ]
      : roleGroups;

  useEffect(() => {
    try {
      if (localStorage.getItem("metatron_sidebar_expanded") === "0") setExpanded(false);
    } catch {
      /* storage blocked */
    }
  }, []);

  function toggle() {
    setExpanded((e) => {
      const next = !e;
      try {
        localStorage.setItem("metatron_sidebar_expanded", next ? "1" : "0");
      } catch {
        /* storage blocked */
      }
      return next;
    });
  }

  const allItems = groups.flatMap((g) => g.items);

  return (
    <div className="flex min-h-[calc(100vh-72px)] text-[var(--text)]">
      <aside
        aria-label={`${roleLabel} menu`}
        className={
          expanded
            ? "sticky top-16 hidden h-[calc(100vh-64px)] w-60 shrink-0 flex-col gap-1 overflow-y-auto border-r border-[var(--border)] px-3 py-6 md:flex"
            : "sticky top-16 hidden h-[calc(100vh-64px)] w-16 shrink-0 flex-col items-center gap-1 overflow-y-auto border-r border-[var(--border)] py-6 md:flex"
        }
      >
        {groups.map((g) => (
          <nav key={g.title} aria-label={g.title} className={expanded ? "flex flex-col gap-0.5" : "flex flex-col items-center gap-1"}>
            {g.items.map((item) => (
              <NavRow key={item.key} item={item} active={isActive(item, pathname)} expanded={expanded} />
            ))}
          </nav>
        ))}

        <div className={expanded ? "mt-auto flex flex-col gap-3 pt-6" : "mt-auto flex flex-col items-center gap-3 pt-6"}>
          {expanded && me && (
            <div className="flex flex-col gap-3 rounded-[var(--radius)] border border-[var(--border)] p-3.5">
              <div className="flex items-center justify-between gap-2">
                <span className="font-mono text-[11px] uppercase tracking-[0.14em] text-[var(--text-muted)]">{tier} plan</span>
                {tier === "Free" && paymentsEnabled && (
                  <button type="button" onClick={() => openUpgrade()} className="text-xs font-semibold text-[var(--accent-fg)] hover:underline">
                    Upgrade
                  </button>
                )}
              </div>
              <Link href={`${base}/kevin`} className="flex items-center gap-2 whitespace-nowrap text-[13px] text-[var(--text)] hover:text-[var(--accent-fg)]">
                <IconBrandWhatsapp size={17} stroke={1.5} className="shrink-0 text-[var(--text-muted)]" />
                <span className="flex-1">Kevin on your phone</span>
                {channel ? (
                  <span className="h-[7px] w-[7px] rounded-full bg-[var(--good)]" title={channel} aria-label={`Connected on ${channel}`} />
                ) : (
                  <span className="text-xs text-[var(--text-muted)]">Set up</span>
                )}
              </Link>
            </div>
          )}
          <button
            type="button"
            onClick={toggle}
            title={expanded ? "Collapse menu" : "Expand menu"}
            aria-label={expanded ? "Collapse menu" : "Expand menu"}
            className={expanded ? "flex h-9 items-center gap-2 self-start rounded-[10px] px-2 text-xs text-[var(--text-muted)] transition-colors hover:bg-[var(--overlay-4)] hover:text-[var(--text)]" : "flex h-9 w-9 items-center justify-center rounded-[10px] text-[var(--text-muted)] transition-colors hover:bg-[var(--overlay-4)] hover:text-[var(--text)]"}
          >
            {expanded ? (
              <>
                <IconLayoutSidebarLeftCollapse size={17} stroke={1.5} />
                Collapse
              </>
            ) : (
              <IconLayoutSidebarLeftExpand size={17} stroke={1.5} />
            )}
          </button>
        </div>
      </aside>
      <div className="flex min-w-0 flex-1 flex-col">
        <div className="flex gap-2 overflow-x-auto border-b border-[var(--border)] px-4 py-3 md:hidden">
          {allItems.map((item) => (
            <MobileLink key={item.key} item={item} active={isActive(item, pathname)} />
          ))}
        </div>
        {children}
      </div>
    </div>
  );
}
