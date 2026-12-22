"use client";

import { usePathname } from "next/navigation";
import { type ReactNode } from "react";
import {
  IconNetwork,
  IconArrowsExchange,
  IconBuilding,
  IconFileText,
  IconHeadset,
  IconLayoutDashboard,
  IconRobot,
  IconUserCircle,
} from "@tabler/icons-react";
import { useAuth } from "@/lib/auth";
import DashboardChrome, { type ChromeNavGroup, type ChromeNavItem } from "@/components/DashboardChrome";
import { useUpgrade } from "@/components/upgrade/UpgradeProvider";
import MetatronLoader from "@/components/MetatronLoader";

// Portfolio was a locked placeholder for a page that doesn't exist; it comes
// back to the nav when that page is built.
export default function InvestorShell({ children }: { children: ReactNode }) {
  const pathname = usePathname();
  const { token, isProTier, loading } = useAuth("INVESTOR");
  const { openUpgrade } = useUpgrade();

  if (loading) {
    return (
      <div className="flex min-h-[calc(100vh-72px)] items-center justify-center">
        <MetatronLoader />
      </div>
    );
  }

  if (!token) return null;

  // The web app is browse + settings (2026-12-12); matches, intros, memos
  // and call notes happen with Kevin on WhatsApp/Telegram and match pages.
  const groups: ChromeNavGroup[] = [
    {
      title: "metatron",
      items: [
        { key: "/investor", href: "/investor", label: "Dashboard", icon: IconLayoutDashboard, kind: "link" },
        { key: "/investor/startups", href: "/investor/startups", label: "Browse Startups", icon: IconBuilding, kind: "link", matchPrefix: true },
        { key: "/investor/network", href: "/investor/network", label: "My Founders", icon: IconNetwork, kind: "link" },
        { key: "/investor/profile", href: "/investor/profile", label: "Investor Profile", icon: IconUserCircle, kind: "link" },
        { key: "/investor/kevin", href: "/investor/kevin", label: "Connect Kevin", icon: IconRobot, kind: "link" },
      ],
    },
  ];

  return (
    <DashboardChrome roleLabel="Investor" pathname={pathname} groups={groups}>
      {children}
    </DashboardChrome>
  );
}
