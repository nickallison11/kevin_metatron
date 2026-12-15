"use client";

import Link from "next/link";
import { usePathname } from "next/navigation";
import type { ReactNode } from "react";

const LOGO_URL = "/metatron-logo.png";

const NAV = [
  { href: "/admin/spend", label: "Spend Console" },
  { href: "/admin/users", label: "Users" },
];

export default function AdminShell({ children }: { children: ReactNode }) {
  const pathname = usePathname();
  const isActive = (href: string) => pathname === href || pathname.startsWith(`${href}/`);

  return (
    <div className="flex min-h-[calc(100vh-72px)] flex-col md:flex-row">
      <aside className="shrink-0 border-b border-[var(--border)] px-4 py-5 md:sticky md:top-[72px] md:h-[calc(100vh-72px)] md:w-60 md:border-b-0 md:border-r md:px-5 md:py-7">
        <Link href="/admin/spend" className="flex items-center gap-2.5 px-2">
          {/* eslint-disable-next-line @next/next/no-img-element */}
          <img src={LOGO_URL} alt="metatron" className="h-7 w-auto object-contain" />
          <span className="rounded-full border border-[var(--border)] px-2 py-0.5 font-mono text-[10px] uppercase tracking-[0.12em] text-[var(--text-muted)]">
            Admin
          </span>
        </Link>
        <nav className="mt-4 flex gap-1 md:mt-8 md:flex-col">
          {NAV.map((n) => (
            <Link
              key={n.href}
              href={n.href}
              className={`relative rounded-[10px] px-3 py-2 text-sm transition-colors ${
                isActive(n.href)
                  ? "bg-[var(--overlay-6)] font-medium text-[var(--text)] before:absolute before:left-0 before:top-2 before:bottom-2 before:w-[3px] before:rounded-full before:bg-[var(--accent)]"
                  : "text-[var(--text-muted)] hover:bg-[var(--overlay-4)] hover:text-[var(--text)]"
              }`}
            >
              {n.label}
            </Link>
          ))}
        </nav>
        <Link
          href="/"
          className="mt-4 hidden px-3 text-xs text-[var(--text-muted)] hover:text-[var(--text)] md:absolute md:bottom-7 md:block"
        >
          ← Back to platform
        </Link>
      </aside>
      <div className="min-w-0 flex-1">{children}</div>
    </div>
  );
}
