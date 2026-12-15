"use client";

import { Suspense, useEffect, useState } from "react";
import { useRouter, useSearchParams } from "next/navigation";
import SignupFlow, { CLAIM_KEY, type SignupRole } from "@/components/onboarding/SignupFlow";
import { API_BASE } from "@/lib/api";

/**
 * Same sign-up as the home page, opened on its own (e.g. from the login
 * page). With ?claim=<token> (from an intro email to someone not on
 * metatron) it opens filled in, and the profile is linked once the account
 * exists.
 */
function SignupPageInner() {
  const router = useRouter();
  const params = useSearchParams();
  const claim = params.get("claim");
  const r = params.get("role") ?? params.get("invite");
  const role: SignupRole | null = r === "investor" ? "investor" : r === "founder" ? "founder" : null;
  const [prefill, setPrefill] = useState<
    { role: SignupRole; email: string | null; domain: string | null } | null | undefined
  >(claim ? undefined : null);

  useEffect(() => {
    if (!claim) return;
    type View = { you?: { role: SignupRole; email?: string | null }; claim?: { expired: boolean; domain: string | null } };
    fetch(`${API_BASE}/outside-intro/${encodeURIComponent(claim)}`)
      .then((res) => (res.ok ? (res.json() as Promise<View>) : null))
      .then((d) => {
        // An expired link signs up normally, with nothing to claim.
        if (!d?.you || !d.claim || d.claim.expired) {
          sessionStorage.removeItem(CLAIM_KEY);
          setPrefill(null);
          return;
        }
        sessionStorage.setItem(CLAIM_KEY, claim);
        setPrefill({ role: d.you.role, email: d.you.email ?? null, domain: d.claim.domain });
      })
      .catch(() => setPrefill(null));
  }, [claim]);

  if (prefill === undefined) return null;
  return (
    <SignupFlow
      initialRole={prefill?.role ?? role}
      initialEmail={prefill?.email ?? null}
      claimDomain={prefill?.domain ?? null}
      referralCode={params.get("ref")?.trim() || null}
      onClose={() => router.push("/")}
    />
  );
}

export default function SignupPage() {
  return (
    <Suspense fallback={null}>
      <SignupPageInner />
    </Suspense>
  );
}
