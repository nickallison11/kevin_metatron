"use client";

import { usePathname } from "next/navigation";
import type { ReactNode } from "react";
import {
  IconNetwork,
  IconArrowsExchange,
  IconHeadset,
  IconLayoutDashboard,
  IconRobot,
  IconUserCircle,
  IconUsers,
} from "@tabler/icons-react";
import { useAuth } from "@/lib/auth";
import DashboardChrome, { type ChromeNavGroup, type ChromeNavItem } from "@/components/DashboardChrome";
import { useUpgrade } from "@/components/upgrade/UpgradeProvider";
import MetatronLoader from "@/components/MetatronLoader";

export default function StartupShell({ children }: { children: ReactNode }) {
  const pathname = usePathname();
  const { token, isProTier, loading } = useAuth();
  const { openUpgrade } = useUpgrade();

  if (loading) {
    return (
      <div className="flex min-h-[calc(100vh-72px)] items-center justify-center">
        <MetatronLoader />
      </div>
    );
  }

  if (!token) return null;

  // The web app is browse + settings (2026-12-12); matches, intros and call
  // notes happen with Kevin on WhatsApp/Telegram and match pages.
  const groups: ChromeNavGroup[] = [
    {
      title: "metatron",
      items: [
        { key: "/startup", href: "/startup", label: "Dashboard", icon: IconLayoutDashboard, kind: "link" },
        { key: "/startup/investors", href: "/startup/investors", label: "Browse Investors", icon: IconUsers, kind: "link", matchPrefix: true },
        { key: "/startup/network", href: "/startup/network", label: "My Investors", icon: IconNetwork, kind: "link" },
        { key: "/startup/profile", href: "/startup/profile", label: "Startup Profile", icon: IconUserCircle, kind: "link" },
        { key: "/startup/kevin", href: "/startup/kevin", label: "Connect Kevin", icon: IconRobot, kind: "link" },
      ],
    },
  ];

  return (
    <DashboardChrome roleLabel="Founder" pathname={pathname} groups={groups}>
      {children}
    </DashboardChrome>
  );
}
