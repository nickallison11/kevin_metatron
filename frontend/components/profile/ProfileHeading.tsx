"use client";

import { useEffect, useRef, useState } from "react";

const eyebrow = "font-mono text-[11px] uppercase tracking-[0.14em] text-[var(--text-muted)]";

function initials(s: string): string {
  return s
    .split(/\s+/)
    .filter(Boolean)
    .slice(0, 2)
    .map((w) => w[0]?.toUpperCase() ?? "")
    .join("");
}

/**
 * Top of a profile page: the logo (click to upload) and the name (click to
 * edit, Enter or leaving the field saves, Escape cancels).
 */
export function ProfileHeading({
  label,
  name,
  placeholder,
  logoUrl,
  sub,
  onUpload,
  onRename,
}: {
  label: string;
  name: string | null | undefined;
  placeholder: string;
  logoUrl: string | null | undefined;
  sub?: string | null;
  onUpload: (file: File) => Promise<string | null>;
  onRename: (name: string) => Promise<string | null>;
}) {
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState(name ?? "");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const [broken, setBroken] = useState(false);
  const file = useRef<HTMLInputElement | null>(null);
  const shown = name?.trim() || placeholder;

  useEffect(() => setBroken(false), [logoUrl]);

  async function save() {
    const v = draft.trim();
    setEditing(false);
    if (!v || v === (name ?? "").trim()) return;
    setBusy(true);
    setErr(await onRename(v));
    setBusy(false);
  }

  async function upload(f: File) {
    setBusy(true);
    setErr(await onUpload(f));
    setBusy(false);
  }

  return (
    <header className="flex flex-col gap-1.5">
      <span className={eyebrow}>{label}</span>
      <div className="flex items-center gap-4">
        <button
          type="button"
          disabled={busy}
          onClick={() => file.current?.click()}
          aria-label={logoUrl ? "Replace logo" : "Upload logo"}
          title={logoUrl ? "Replace logo" : "Upload logo"}
          className="group relative h-16 w-16 shrink-0 overflow-hidden rounded-[14px] disabled:opacity-60"
        >
          {logoUrl && !broken ? (
            // eslint-disable-next-line @next/next/no-img-element
            <img
              src={logoUrl}
              alt=""
              onError={() => setBroken(true)}
              className="h-full w-full border border-[var(--border)] bg-white object-contain p-1.5"
              style={{ borderRadius: 14 }}
            />
          ) : (
            <span className="flex h-full w-full items-center justify-center rounded-[14px] border-[1.5px] border-dashed border-[var(--overlay-12)] text-lg font-semibold text-[var(--text-muted)] group-hover:border-metatron-accent">
              {initials(shown) || "+"}
            </span>
          )}
          <span className="absolute inset-0 hidden items-center justify-center rounded-[14px] bg-black/50 text-xs font-medium text-white group-hover:flex">
            {logoUrl ? "Replace" : "Upload"}
          </span>
        </button>
        <input
          ref={file}
          type="file"
          accept="image/png,image/jpeg,image/webp"
          className="hidden"
          onChange={(e) => {
            const f = e.target.files?.[0];
            e.target.value = "";
            if (f) void upload(f);
          }}
        />
        {editing ? (
          <input
            autoFocus
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            onBlur={() => void save()}
            onKeyDown={(e) => {
              if (e.key === "Enter") void save();
              if (e.key === "Escape") setEditing(false);
            }}
            aria-label="Name"
            className="min-w-0 flex-1 rounded-[10px] border border-metatron-accent/60 bg-transparent px-2 py-1 text-[28px] font-semibold tracking-tight text-[var(--text)] outline-none"
          />
        ) : (
          <button
            type="button"
            onClick={() => {
              setDraft(name ?? "");
              setEditing(true);
            }}
            title="Edit name"
            className="min-w-0 truncate rounded-[10px] px-2 py-1 text-left text-[28px] font-semibold tracking-tight text-[var(--text)] hover:bg-[var(--overlay-4)]"
          >
            {shown}
          </button>
        )}
      </div>
      {sub && <p className="text-[15px] text-[var(--text-muted)]">{sub}</p>}
      {err && <p className="text-sm text-[var(--danger)]">{err}</p>}
    </header>
  );
}
