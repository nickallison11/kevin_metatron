"use client";
import { getCached } from "@/lib/getCached";

import Link from "next/link";
import { usePathname, useRouter } from "next/navigation";
import type { ReactNode } from "react";
import { useEffect, useState } from "react";

import {
  AUTH_CHANGED_EVENT,
  clearTokens,
  getAccessToken,
  startAutoRefresh,
} from "@/lib/tokenStore";
import MessagingWidget from "@/components/MessagingWidget";
import AccountMenu from "@/components/AccountMenu";
import UpgradeProvider from "@/components/upgrade/UpgradeProvider";
import type { MeResponse } from "@/lib/me";

const LOGO_URL = "/metatron-logo.png";

function decodeRoleFromJwt(token: string): string | null {
  try {
    const parts = token.split(".");
    if (parts.length < 2) return null;
    const payload = parts[1];
    const base64 = payload.replace(/-/g, "+").replace(/_/g, "/");
    const padLen = (4 - (base64.length % 4)) % 4;
    const normalized = base64 + "=".repeat(padLen);
    const json = atob(normalized);
    const parsed = JSON.parse(json) as { role?: unknown };
    return typeof parsed.role === "string" ? parsed.role : null;
  } catch {
    return null;
  }
}

function dashboardPathForRole(role: string | null | undefined): string {
  switch (role) {
    case "INVESTOR":
      return "/investor";
    case "INTERMEDIARY":
      return "/connector";
    default:
      return "/startup";
  }
}

export default function AppShell({ children }: { children: ReactNode }) {
  // "system" follows the device; the saved choice is in localStorage.
  const [themePref, setThemePref] = useState<"dark" | "light" | "system">("system");
  const [systemLight, setSystemLight] = useState(false);
  const theme: "dark" | "light" = themePref === "system" ? (systemLight ? "light" : "dark") : themePref;
  // The inline script in app/layout.tsx sets the class before paint; don't
  // touch it until the saved theme has been read, or light mode flashes dark.
  const [themeReady, setThemeReady] = useState(false);

  useEffect(() => {
    const stored = localStorage.getItem("metatron_theme");
    if (stored === "light" || stored === "dark") setThemePref(stored);
    const mq = window.matchMedia("(prefers-color-scheme: light)");
    setSystemLight(mq.matches);
    const onChange = (e: MediaQueryListEvent) => setSystemLight(e.matches);
    mq.addEventListener("change", onChange);
    setThemeReady(true);
    return () => mq.removeEventListener("change", onChange);
  }, []);
  const [token, setToken] = useState<string | null>(null);
  const [me, setMe] = useState<MeResponse | null>(null);
  const router = useRouter();
  const pathname = usePathname();

  useEffect(() => {
    if (!themeReady) return;
    const root = document.documentElement;
    if (theme === "light") {
      root.classList.add("light");
    } else {
      root.classList.remove("light");
    }
  }, [theme, themeReady]);

  useEffect(() => {
    setToken(getAccessToken());
    startAutoRefresh();

    function onStorage(e: StorageEvent) {
      if (e.key === "metatron_token") {
        setToken(e.newValue);
      }
    }
    function onAuthChanged() {
      setToken(getAccessToken());
    }

    window.addEventListener("storage", onStorage);
    window.addEventListener(AUTH_CHANGED_EVENT, onAuthChanged);
    return () => {
      window.removeEventListener("storage", onStorage);
      window.removeEventListener(AUTH_CHANGED_EVENT, onAuthChanged);
    };
  }, []);

  useEffect(() => {
    setToken(getAccessToken());
  }, [pathname]);

  useEffect(() => {
    if (!token) {
      setMe(null);
      return;
    }
    let cancelled = false;
    void getCached<MeResponse>("/auth/me", token).then((data) => {
      if (!cancelled) setMe(data);
    });
    return () => {
      cancelled = true;
    };
  }, [token]);

  function chooseTheme(pref: "dark" | "light" | "system") {
    setThemePref(pref);
    try {
      if (pref === "system") localStorage.removeItem("metatron_theme");
      else localStorage.setItem("metatron_theme", pref);
    } catch {
      /* storage blocked */
    }
  }

  const role = token ? decodeRoleFromJwt(token) : null;
  const dashboardHref = dashboardPathForRole(role);
  const loggedIn = Boolean(token);

  function logOut() {
    clearTokens();
    setToken(null);
    router.push("/login");
  }

  // Only once the server accepts the token: an expired session left in
  // storage must not show the avatar and bell (e.g. on the landing page).
  const accountMenu = token && me ? (
    <AccountMenu token={token} role={role} me={me} themePref={themePref} onChooseTheme={chooseTheme} onLogout={logOut} />
  ) : null;

  // Match pages (/m/...) are opened from WhatsApp/Telegram, intro pages
  // (/intro/...) from email: no site chrome.
  if (pathname?.startsWith("/m/") || pathname?.startsWith("/intro/")) {
    return <UpgradeProvider>{children}</UpgradeProvider>;
  }

  return (
    <UpgradeProvider>
      <div className="grid-bg" aria-hidden />
      <div className="orb" aria-hidden />

      <div className="relative min-h-screen">
      <nav className="nav-metatron">
        {/* Logo */}
        {/* The column stretches; the link stays the size of the logo. */}
        <div className="flex shrink-0 items-center md:flex-1">
          <Link href={loggedIn ? dashboardHref : "/"} className="flex items-center rounded-[10px]">
            {/* eslint-disable-next-line @next/next/no-img-element */}
            <img
              src={LOGO_URL}
              alt="metatron"
              height={34}
              width={30}
              className="h-[34px] w-auto"
            />
          </Link>
        </div>

        {/* Desktop nav links — centered, hidden on mobile */}
        <div className="hidden min-w-0 flex-1 items-center justify-center gap-x-6 md:flex">
          {/* Logged-in navigation (Admin included) lives in the dashboard's menu. */}
        </div>

        {/* Desktop right controls — hidden on mobile */}
        <div className="hidden flex-1 items-center justify-end gap-3 md:flex">
          {accountMenu}
        </div>

        {/* Mobile right — no menu button: the dashboard tabs already cover navigation. */}
        <div className="flex items-center gap-3 md:hidden">
          {accountMenu}
        </div>
      </nav>

      <div className="relative z-[1] min-h-[calc(100vh-72px)]">
        {children}
      </div>
      </div>
      {/* MessagingWidget hidden — Kevin lives on /startup/kevin */}
    </UpgradeProvider>
  );
}
