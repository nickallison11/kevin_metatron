"use client";

// "Ask Kevin to reach out": the draft, approved and sent from the contact
// dialog. Nothing goes out before the user presses Send.

import { useCallback, useEffect, useRef, useState } from "react";
import { API_BASE, authHeaders, authJsonHeaders } from "@/lib/api";
import MetatronLoader from "@/components/MetatronLoader";

export type ReachStatus = { contact_id: string; status: "scheduled" | "waiting" | "connected" | "passed" | "no_reply"; sent_at: string };
export type ReachOuts = { sent: ReachStatus[]; used: number; limit: number };

export const REACH_LABEL: Record<ReachStatus["status"], string> = {
  scheduled: "Scheduled",
  waiting: "Waiting",
  connected: "Connected",
  passed: "Passed",
  no_reply: "No reply",
};

type Draft = { message: string; has_deck: boolean; email: string; on_metatron: boolean; replies_to: string | null; /** Outside metatron: the day it goes out. */ goes_out: string | null };
type Block = { code: string; text: string };

const MAX = 1500;
const btn =
  "inline-flex min-h-10 items-center justify-center whitespace-nowrap rounded-[10px] border border-[var(--overlay-12)] px-4 text-[13px] font-medium text-[var(--text)] hover:bg-[var(--overlay-4)] disabled:opacity-50";
const btnPrimary =
  "inline-flex min-h-10 items-center justify-center whitespace-nowrap rounded-[10px] bg-metatron-accent px-4 text-[13px] font-semibold text-white hover:bg-metatron-accent-hover disabled:opacity-50";
const input =
  "w-full rounded-[10px] border border-[var(--overlay-12)] bg-[var(--bg)] px-3.5 py-2.5 text-sm text-[var(--text)] outline-none focus:border-metatron-accent";

export function ReachOut({
  contactId,
  token,
  only,
  typeReason,
  profileHref,
  left,
  check,
  confirmType,
  saveEmail,
  onBack,
  onSent,
}: {
  contactId: string;
  token: string;
  only: "investor" | "founder";
  typeReason: string | null;
  profileHref: string;
  /** Messages left this week. */
  left: number;
  /** Kevin looks the contact up; resolves when done. */
  check: () => Promise<void>;
  confirmType: () => Promise<void>;
  /** False when it couldn't be saved. */
  saveEmail: (email: string) => Promise<boolean>;
  onBack: () => void;
  /** With the day it goes out, or null when it went straight away. */
  onSent: (goesOut: string | null) => void;
}) {
  const [draft, setDraft] = useState<Draft | null>(null);
  const [block, setBlock] = useState<Block | null>(null);
  const [message, setMessage] = useState("");
  const [shareDeck, setShareDeck] = useState(false);
  const [confirmed, setConfirmed] = useState(false);
  const [email, setEmail] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [working, setWorking] = useState("Writing");

  const actions = useRef({ check, confirmType, saveEmail });
  actions.current = { check, confirmType, saveEmail };

  const load = useCallback(async (): Promise<Block | null> => {
    setError(null);
    const r = await fetch(`${API_BASE}/reach-out/${contactId}/draft`, { method: "POST", headers: authHeaders(token) }).catch(() => null);
    if (!r?.ok) {
      setError((r && r.status === 429 && (await r.text())) || "Kevin couldn't write a draft. Try again.");
      return null;
    }
    const d = (await r.json()) as Draft & { block?: Block };
    if (d.block) return d.block;
    setBlock(null);
    setDraft(d);
    setMessage(d.message);
    return null;
  }, [contactId, token]);

  const started = useRef(false);
  useEffect(() => {
    // Once: a second run would pay for a second check.
    if (started.current) return;
    started.current = true;
    void (async () => {
      let b = await load();
      if (b?.code === "check") {
        setWorking("Checking");
        await actions.current.check();
        setWorking("Writing");
        b = await load();
      }
      setBlock(b);
    })();
  }, [load]);

  async function fix(step: () => Promise<boolean | void>) {
    setBusy(true);
    setError(null);
    const ok = await step();
    if (ok === false) setError("That didn't work. Try again.");
    else setBlock(await load());
    setBusy(false);
  }

  async function send() {
    setBusy(true);
    setError(null);
    const r = await fetch(`${API_BASE}/reach-out/${contactId}/send`, {
      method: "POST",
      headers: authJsonHeaders(token),
      body: JSON.stringify({ message, share_deck: shareDeck && Boolean(draft?.has_deck), confirmed }),
    }).catch(() => null);
    setBusy(false);
    if (r?.ok) onSent(draft?.goes_out ?? null);
    else setError((await r?.text()) || "The message couldn't be sent. Try again.");
  }

  const needsType = block?.code === "check" || block?.code === "mismatch";
  const needsEmail = block?.code === "email" || block?.code === "bad_email";
  const back = (
    <button type="button" onClick={onBack} disabled={busy} className={btn}>
      Back
    </button>
  );
  const problem = error && (
    <p role="alert" className="text-[13px] text-[var(--danger)]">
      {error}
    </p>
  );

  if (block)
    return (
      <div className="flex flex-col gap-4">
        <p className="text-sm">{block.text}</p>
        {block.code === "mismatch" && typeReason && <p className="text-[13px] text-[var(--text-muted)]">{typeReason}</p>}
        {needsEmail && (
          <label className="flex flex-col gap-1.5 text-[13px] font-semibold">
            <span>Email</span>
            <input type="email" value={email} onChange={(e) => setEmail(e.target.value)} placeholder="name@example.com" className={`${input} font-normal`} />
          </label>
        )}
        {problem}
        <div className="flex flex-wrap gap-2">
          {needsType && (
            <button type="button" disabled={busy} onClick={() => void fix(() => actions.current.confirmType())} className={btnPrimary}>
              {only === "investor" ? "Is an investor" : "Is a founder"}
            </button>
          )}
          {needsEmail && (
            <button type="button" disabled={busy || !email.includes("@")} onClick={() => void fix(() => actions.current.saveEmail(email.trim()))} className={btnPrimary}>
              {busy ? "Saving…" : "Save"}
            </button>
          )}
          {block.code === "profile" && (
            <a href={profileHref} className={btnPrimary}>
              Open profile
            </a>
          )}
          {block.code === "error" && (
            <button type="button" disabled={busy} onClick={() => void fix(async () => {})} className={btnPrimary}>
              Try again
            </button>
          )}
          {back}
        </div>
      </div>
    );

  if (!draft)
    return error ? (
      <div className="flex flex-col gap-4">
        {problem}
        <div className="flex gap-2">
          <button type="button" disabled={busy} onClick={() => void fix(async () => {})} className={btnPrimary}>
            Try again
          </button>
          {back}
        </div>
      </div>
    ) : (
      <MetatronLoader compact label={working} />
    );

  return (
    <div className="flex flex-col gap-4">
      <label className="flex flex-col gap-1.5 text-[13px] font-semibold">
        <span>Message to {draft.email}</span>
        <textarea value={message} onChange={(e) => setMessage(e.target.value)} rows={10} maxLength={MAX} className={`${input} resize-y font-normal leading-relaxed`} />
      </label>
      <div className="flex flex-col gap-2.5 text-sm">
        {draft.has_deck && (
          <label className="flex items-center gap-2.5">
            <input type="checkbox" checked={shareDeck} onChange={(e) => setShareDeck(e.target.checked)} />
            Include my pitch deck
          </label>
        )}
        <label className="flex items-center gap-2.5">
          <input type="checkbox" checked={confirmed} onChange={(e) => setConfirmed(e.target.checked)} />
          I&apos;m allowed to contact this person
        </label>
      </div>
      <p className="text-[13px] text-[var(--text-muted)]">
        {draft.goes_out ? `Goes out ${draft.goes_out}. Kevin emails each person at most once a week. ` : draft.replies_to ? `Replies go to ${draft.replies_to}. ` : ""}One message per person. {left} left this week.
      </p>
      {problem}
      <div className="flex flex-wrap gap-2">
        <button type="button" disabled={busy || !confirmed || message.trim().length < 20} onClick={() => void send()} className={btnPrimary}>
          {busy ? "Sending…" : "Send"}
        </button>
        {back}
      </div>
    </div>
  );
}
