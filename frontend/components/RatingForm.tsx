"use client";

// Reviewing a startup (2026-12-13): platform accounts only, one review each.
// Once written, the box shows your review with Edit; there is no delete. The
// reviewer chooses whether their name shows ("TLCOM · Investor") or not
// ("Verified investor").

import Link from "next/link";
import { useCallback, useEffect, useState } from "react";
import { useRouter } from "next/navigation";
import { API_BASE, authJsonHeaders } from "@/lib/api";
import { getAccessToken } from "@/lib/tokenStore";

type Review = {
  id: string;
  label: string;
  overall_stars: number;
  team_score: number | null;
  market_score: number | null;
  traction_score: number | null;
  product_score: number | null;
  comment: string | null;
};

type Mine = { review: Review | null; named_label: string; hidden_label: string };

const DIMENSIONS = [
  ["team_score", "Team"],
  ["market_score", "Market"],
  ["traction_score", "Traction"],
  ["product_score", "Product"],
] as const;

function StarPicker({ value, onChange, disabled }: { value: number; onChange?: (v: number) => void; disabled?: boolean }) {
  return (
    <div className="flex gap-1">
      {[1, 2, 3, 4, 5].map((n) =>
        onChange ? (
          <button
            key={n}
            type="button"
            disabled={disabled}
            onClick={() => onChange(n)}
            aria-label={`${n} star${n === 1 ? "" : "s"}`}
            className={`text-xl leading-none transition-colors disabled:opacity-40 ${n <= value ? "text-metatron-accent" : "text-[var(--border)]"}`}
          >
            ★
          </button>
        ) : (
          <span key={n} aria-hidden className={`text-base leading-none ${n <= value ? "text-metatron-accent" : "text-[var(--border)]"}`}>
            ★
          </span>
        ),
      )}
    </div>
  );
}

const box = "flex flex-col gap-4 rounded-[var(--radius)] border border-[var(--border)] bg-[var(--bg-card)] p-5";

export function RatingForm({ startupUserId }: { startupUserId: string }) {
  const router = useRouter();
  const [token, setToken] = useState<string | null>(null);
  const [mine, setMine] = useState<Mine | null>(null);
  const [loaded, setLoaded] = useState(false);
  const [editing, setEditing] = useState(false);

  const [overall, setOverall] = useState(0);
  const [scores, setScores] = useState<Record<string, number>>({});
  const [comment, setComment] = useState("");
  const [showName, setShowName] = useState(true);
  const [submitting, setSubmitting] = useState(false);
  const [message, setMessage] = useState<string | null>(null);

  const load = useCallback(async (t: string) => {
    const res = await fetch(`${API_BASE}/ratings/startups/${startupUserId}/mine`, { headers: authJsonHeaders(t) }).catch(() => null);
    const data = res?.ok ? ((await res.json()) as Mine) : null;
    setMine(data);
    setLoaded(true);
    return data;
  }, [startupUserId]);

  useEffect(() => {
    const t = getAccessToken();
    setToken(t);
    if (t) void load(t);
    else setLoaded(true);
  }, [load]);

  function startEdit() {
    const r = mine?.review;
    setOverall(r?.overall_stars ?? 0);
    setScores(Object.fromEntries(DIMENSIONS.map(([k]) => [k, r?.[k] ?? 0])));
    setComment(r?.comment ?? "");
    setShowName(r ? r.label === mine?.named_label : true);
    setMessage(null);
    setEditing(true);
  }

  async function submit() {
    if (!token) return;
    if (overall < 1) {
      setMessage("Choose an overall rating.");
      return;
    }
    setSubmitting(true);
    setMessage(null);
    const res = await fetch(`${API_BASE}/ratings/startups/${startupUserId}`, {
      method: "POST",
      headers: authJsonHeaders(token),
      body: JSON.stringify({
        overall_stars: overall,
        ...Object.fromEntries(DIMENSIONS.map(([k]) => [k, scores[k] || undefined])),
        comment: comment.trim() || undefined,
        show_name: showName,
      }),
    }).catch(() => null);
    setSubmitting(false);
    if (!res?.ok) {
      setMessage(res?.status === 403 ? "You can't review your own startup." : (res && (await res.text())) || "Could not save your review.");
      return;
    }
    await load(token);
    setEditing(false);
    // Reload the page's reviews and community score.
    router.refresh();
  }

  if (!loaded) return null;

  if (!token) {
    return (
      <div className={box}>
        <h3 className="text-sm font-semibold">Review this startup</h3>
        <p className="text-sm text-[var(--text-muted)]">Reviews come from founders, investors and connectors on metatron.</p>
        <Link href="/login" className="w-fit text-sm font-medium text-[var(--accent-fg)] hover:underline">
          Sign in to review
        </Link>
      </div>
    );
  }

  const r = mine?.review;
  if (r && !editing) {
    return (
      <div className={box}>
        <div className="flex items-center justify-between gap-3">
          <h3 className="text-sm font-semibold">Your review</h3>
          <button
            type="button"
            onClick={startEdit}
            className="inline-flex min-h-9 items-center rounded-[10px] border border-[var(--overlay-12)] px-3.5 text-[13px] font-medium hover:bg-[var(--overlay-4)]"
          >
            Edit
          </button>
        </div>
        <div className="flex items-center justify-between gap-3">
          <span className="text-sm">Overall</span>
          <StarPicker value={r.overall_stars} />
        </div>
        {DIMENSIONS.some(([k]) => r[k]) && (
          <div className="flex flex-col gap-1.5">
            {DIMENSIONS.filter(([k]) => r[k]).map(([k, l]) => (
              <div key={k} className="flex items-center justify-between gap-3 text-xs text-[var(--text-muted)]">
                {l}
                <StarPicker value={r[k] ?? 0} />
              </div>
            ))}
          </div>
        )}
        {r.comment && <p className="text-sm text-[var(--text-muted)]">{r.comment}</p>}
        <span className="text-xs text-[var(--text-muted)]">Shown as {r.label}</span>
      </div>
    );
  }

  if (!editing) {
    return (
      <div className={box}>
        <h3 className="text-sm font-semibold">Review this startup</h3>
        <button
          type="button"
          onClick={startEdit}
          className="w-full rounded-lg bg-metatron-accent px-4 py-2 text-sm font-semibold text-white hover:bg-metatron-accent-hover"
        >
          Write a review
        </button>
      </div>
    );
  }

  return (
    <div className={`${box} border-metatron-accent/60`}>
      <h3 className="text-sm font-semibold">{r ? "Edit your review" : "Review this startup"}</h3>

      <div className="flex items-center justify-between gap-4">
        <span className="text-sm font-medium">Overall</span>
        <StarPicker value={overall} onChange={setOverall} disabled={submitting} />
      </div>
      <div className="flex flex-col gap-2">
        {DIMENSIONS.map(([k, l]) => (
          <div key={k} className="flex items-center justify-between gap-4">
            <span className="text-xs text-[var(--text-muted)]">{l}</span>
            <StarPicker value={scores[k] ?? 0} onChange={(v) => setScores((s) => ({ ...s, [k]: v }))} disabled={submitting} />
          </div>
        ))}
      </div>

      <textarea
        value={comment}
        onChange={(e) => setComment(e.target.value.slice(0, 500))}
        placeholder="Comment (optional, up to 500 characters)"
        rows={3}
        className="w-full rounded-lg border border-[var(--border)] bg-[var(--bg)] p-3 text-sm text-[var(--text)] placeholder:text-[var(--text-muted)]"
      />

      {mine && (
        <fieldset className="flex flex-col gap-1.5 text-sm">
          <legend className="mb-1 text-xs text-[var(--text-muted)]">Show as</legend>
          <label className="flex items-center gap-2">
            <input type="radio" name="show-name" checked={showName} onChange={() => setShowName(true)} className="accent-[var(--accent)]" />
            {mine.named_label}
          </label>
          <label className="flex items-center gap-2">
            <input type="radio" name="show-name" checked={!showName} onChange={() => setShowName(false)} className="accent-[var(--accent)]" />
            {mine.hidden_label}
          </label>
        </fieldset>
      )}

      <div className="flex gap-2">
        {(r || editing) && (
          <button
            type="button"
            onClick={() => setEditing(false)}
            className="flex-1 rounded-lg border border-[var(--overlay-12)] px-4 py-2 text-sm font-medium hover:bg-[var(--overlay-4)]"
          >
            Cancel
          </button>
        )}
        <button
          type="button"
          onClick={() => void submit()}
          disabled={submitting}
          className="flex-[2] rounded-lg bg-metatron-accent px-4 py-2 text-sm font-semibold text-white hover:bg-metatron-accent-hover disabled:opacity-40"
        >
          {submitting ? "Saving…" : r ? "Save" : "Submit review"}
        </button>
      </div>

      {message && <p className="text-xs text-[var(--danger)]">{message}</p>}
    </div>
  );
}
