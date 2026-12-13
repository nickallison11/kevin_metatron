"use client";

import Link from "next/link";
import type { ReactNode } from "react";

/** Goes to the person's page (where the match card is); without one, opens the card. */
export function MatchLink({ href, onOpen, className, children }: { href: string | null; onOpen: () => void; className: string; children: ReactNode }) {
  return href ? (
    <Link href={href} className={className}>
      {children}
    </Link>
  ) : (
    <button type="button" onClick={onOpen} className={className}>
      {children}
    </button>
  );
}
