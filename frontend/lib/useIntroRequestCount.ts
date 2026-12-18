"use client";

import { useEffect, useState } from "react";
import { usePathname } from "next/navigation";
import { getCached } from "@/lib/getCached";

type ReceivedIntroState = { intro_accepted_at: string | null; intro_passed_at: string | null };

/**
 * Intro requests still waiting on this user (neither accepted nor passed),
 * for the badge on the Matches nav item. Refreshes on navigation so the
 * badge drops after the user accepts or passes on the Matches page.
 */
export function useIntroRequestCount(token: string | null): number {
  const [count, setCount] = useState(0);
  const pathname = usePathname();

  useEffect(() => {
    if (!token) return;
    let cancelled = false;
    void getCached<ReceivedIntroState[]>("/kevin-matches/received-intros", token).then((rows) => {
      if (!cancelled && rows) setCount(rows.filter((r) => !r.intro_accepted_at && !r.intro_passed_at).length);
    });
    return () => {
      cancelled = true;
    };
  }, [token, pathname]);

  return count;
}
