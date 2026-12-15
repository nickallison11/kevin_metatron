import { API_BASE } from "@/lib/api";

/**
 * Set when someone opens "Claim profile" (or "Sign in") on an intro page for
 * a person not on metatron: the profile to link once they are signed in,
 * whether they sign up or sign in to an account they already have.
 */
export const CLAIM_KEY = "metatron_claim";

/** Why the last claim was refused, shown on the intro page it came from. */
export const CLAIM_ERROR_KEY = "metatron_claim_error";

/**
 * Links the claimed profile to the signed-in account, once. Returns where to
 * go when the claim was refused (the intro page, with the reason), or null
 * to carry on as usual.
 */
export async function finishClaim(token: string): Promise<string | null> {
  const claim = typeof window !== "undefined" ? sessionStorage.getItem(CLAIM_KEY) : null;
  if (!claim) return null;
  sessionStorage.removeItem(CLAIM_KEY);
  const r = await fetch(`${API_BASE}/outside-intro/${encodeURIComponent(claim)}/claim`, {
    method: "POST",
    headers: { Authorization: `Bearer ${token}` },
  }).catch(() => null);
  if (!r || r.ok) return null;
  sessionStorage.setItem(CLAIM_ERROR_KEY, (await r.text().catch(() => "")) || "This profile couldn't be claimed.");
  return `/intro/${encodeURIComponent(claim)}?claim=refused`;
}

/** Whether an email is at the company domain (or one of its subdomains). */
export function atDomain(email: string, domain: string): boolean {
  const d = email.trim().toLowerCase().split("@")[1] ?? "";
  return d === domain || d.endsWith(`.${domain}`);
}
