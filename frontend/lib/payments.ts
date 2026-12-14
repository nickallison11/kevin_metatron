import { useEffect, useState } from "react";
import { API_BASE } from "@/lib/api";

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
    fetch(`${API_BASE}/commerce/config`)
      .then((r) => (r.ok ? r.json() : null))
      .then((d: { payments_enabled?: boolean } | null) => {
        if (!cancelled) setEnabled(d?.payments_enabled === true);
      })
      .catch(() => {
        if (!cancelled) setEnabled(false);
      });
    return () => {
      cancelled = true;
    };
  }, []);
  return enabled;
}
