"use client";

import { usePathname } from "next/navigation";
import { useEffect, useState, type ReactNode } from "react";
import {
  IconBuilding,
  IconGift,
  IconLayoutDashboard,
  IconNetwork,
  IconRobot,
  IconUserCircle,
  IconUsers,
  IconUsersPlus,
} from "@tabler/icons-react";
import { API_BASE, authJsonHeaders } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import DashboardChrome, { type ChromeNavGroup, type ChromeNavItem } from "@/components/DashboardChrome";
import { useUpgrade } from "@/components/upgrade/UpgradeProvider";
import MetatronLoader from "@/components/MetatronLoader";

export default function ConnectorShell({ children }: { children: ReactNode }) {
  const pathname = usePathname();
  const { openUpgrade } = useUpgrade();
  const { token, loading } = useAuth("INTERMEDIARY");
  const [isPaid, setIsPaid] = useState(false);

  useEffect(() => {
    if (!token) return;
    let cancelled = false;
    void (async () => {
      try {
        const res = await fetch(`${API_BASE}/connector-profile`, {
          headers: authJsonHeaders(token),
        });
        if (!res.ok) return;
        const data = (await res.json()) as { connector_tier?: string | null };
        if (!cancelled) setIsPaid(data.connector_tier === "paid" || data.connector_tier === "connector_basic");
      } catch {
        /* ignore */
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [token]);

  if (loading) {
    return (
      <div className="flex min-h-[calc(100vh-72px)] items-center justify-center">
        <MetatronLoader />
      </div>
    );
  }

  if (!token) return null;

  // The web app is browse + their network + settings (2026-12-12).
  const groups: ChromeNavGroup[] = [
    {
      title: "metatron",
      items: [
        { key: "/connector", href: "/connector", label: "Dashboard", icon: IconLayoutDashboard, kind: "link" },
        { key: "/connector/startups", href: "/connector/startups", label: "Browse Startups", icon: IconBuilding, kind: "link", matchPrefix: true },
        { key: "/connector/investors", href: "/connector/investors", label: "Browse Investors", icon: IconUsers, kind: "link", matchPrefix: true },
        { key: "/connector/network", href: "/connector/network", label: "My Network", icon: IconNetwork, kind: "link" },
        { key: "/connector/profile", href: "/connector/profile", label: "Connector Profile", icon: IconUserCircle, kind: "link" },
        { key: "/connector/kevin", href: "/connector/kevin", label: "Connect Kevin", icon: IconRobot, kind: "link" },
      ],
    },
  ];

  return (
    <DashboardChrome roleLabel="Connector" pathname={pathname} groups={groups}>
      {children}
    </DashboardChrome>
  );
}
