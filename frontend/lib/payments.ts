import { getCached } from "@/lib/getCached";
import { useEffect, useState } from "react";

/**
 * Whether paid plans can be bought right now. The backend's PAYMENTS_ENABLED
 * setting decides. Until it answers this is `null` (still loading): falsy, so
 * pay buttons never flash on, and pages can show loading instead of
 * "coming soon".
 */
export function usePaymentsEnabled(): boolean | null {
  const [enabled, setEnabled] = useState<boolean | null>(null);
  useEffect(() => {
    let cancelled = false;
    // Site-wide setting: one fetch serves every component for 5 minutes.
    void getCached<{ payments_enabled?: boolean }>("/commerce/config", null, 300000).then((d) => {
      if (!cancelled) setEnabled(d?.payments_enabled === true);
    });
    return () => {
      cancelled = true;
    };
  }, []);
  return enabled;
}
