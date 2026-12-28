"use client";

import { useCallback, useEffect, useState } from "react";
import { API_BASE, authHeaders, authJsonHeaders } from "@/lib/api";
import { CheckLists, type Line } from "@/components/match/Checks";
import { ProfileSection, editBtn } from "@/components/profile/ProfileSection";
import MetatronLoader from "@/components/MetatronLoader";

type Own = {
  checked: Line[];
  claims: Line[];
  not_found: string[];
  /** What to fix, when the website couldn't be checked. */
  note: string | null;
  /** Kevin is reading the website right now. */
  pending: boolean;
  checked_at: string | null;
};

/**
 * What Kevin confirmed about you, as matches see it, so a mistake can be
 * fixed first. `website` reloads it when the saved address changes.
 */
export function OwnChecks({ token, website, seenBy }: { token: string | null; website?: string | null; seenBy: "Investors" | "Founders" }) {
  const [data, setData] = useState<Own | null>(null);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);

  const load = useCallback(
    async (again = false) => {
      if (!token) return;
      const res = await fetch(`${API_BASE}/company-checks/me`, again ? { method: "POST", headers: authJsonHeaders(token) } : { headers: authHeaders(token) }).catch(() => null);
      setFailed(!res?.ok);
      if (res?.ok) setData((await res.json()) as Own);
    },
    [token],
  );

  useEffect(() => {
    void load();
  }, [load, website]);

  // A first check takes a few seconds: look again until it is done.
  useEffect(() => {
    if (!data?.pending) return;
    const t = window.setTimeout(() => void load(), 6000);
    return () => window.clearTimeout(t);
  }, [data, load]);

  if (!token || (!data && failed)) return null;
  return (
    <ProfileSection id="sec-checks" title="Checked by Kevin" note={`${seenBy} see this`}>
      {!data || busy ? (
        <MetatronLoader compact />
      ) : (
        <>
          {data.note && <p className="text-sm text-[var(--text-muted)]">{data.note}</p>}
          <CheckLists own checks={{ checked: data.checked, says_label: "Your website says", says: data.claims, not_found: data.not_found, checked_at: data.checked_at }} />
          {website && !data.pending && (
            <button
              type="button"
              className={`${editBtn} w-fit`}
              onClick={() => {
                setBusy(true);
                void load(true).finally(() => setBusy(false));
              }}
            >
              Check again
            </button>
          )}
          {failed && <p className="text-sm text-[var(--danger)]">That didn&apos;t work. Please try again.</p>}
        </>
      )}
    </ProfileSection>
  );
}
