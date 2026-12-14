import { API_BASE } from "@/lib/api";

/**
 * Set when someone opens "Claim profile" (or "Sign in") on an intro page for
 * a person not on metatron: the profile to link once they are signed in,
 * whether they sign up or sign in to an account they already have.
 */
export const CLAIM_KEY = "metatron_claim";

/** Links the claimed profile to the signed-in account (best effort, once). */
export async function finishClaim(token: string) {
  const claim = typeof window !== "undefined" ? sessionStorage.getItem(CLAIM_KEY) : null;
  if (!claim) return;
  sessionStorage.removeItem(CLAIM_KEY);
  await fetch(`${API_BASE}/outside-intro/${encodeURIComponent(claim)}/claim`, {
    method: "POST",
    headers: { Authorization: `Bearer ${token}` },
  }).catch(() => null);
}
