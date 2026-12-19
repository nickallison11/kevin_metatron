"use client";

import { LogoImg, WIDE_RATIO, useLogoRatio } from "@/components/LogoImg";
import { InlineEdit } from "@/components/profile/InlineEdit";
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
  iconUrl,
  sub,
  subPlaceholder = "Add a tagline",
  onUpload,
  onRename,
  onSubSave,
  onIconUpload,
  onIconRemove,
}: {
  label: string;
  name: string | null | undefined;
  placeholder: string;
  logoUrl: string | null | undefined;
  /** Square icon cards show instead of a wide logo. */
  iconUrl?: string | null;
  sub?: string | null;
  subPlaceholder?: string;
  onUpload: (file: File) => Promise<string | null>;
  onRename: (name: string) => Promise<string | null>;
  /** Makes the line under the name editable in place. */
  onSubSave?: (v: string) => Promise<string | null>;
  /** With these, a wide logo gets a "Card icon" slot next to it. */
  onIconUpload?: (file: File) => Promise<string | null>;
  onIconRemove?: () => Promise<string | null>;
}) {
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState(name ?? "");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const [broken, setBroken] = useState(false);
  const file = useRef<HTMLInputElement | null>(null);
  const iconFile = useRef<HTMLInputElement | null>(null);
  const wide = useLogoRatio(logoUrl && !broken ? logoUrl : null) > WIDE_RATIO;
  const showIcon = !!onIconUpload && (wide || !!iconUrl);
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

  async function run(fn: () => Promise<string | null>) {
    setBusy(true);
    setErr(await fn());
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
          className={`group relative h-16 shrink-0 overflow-hidden rounded-[14px] disabled:opacity-60 ${wide ? "" : "w-16"}`}
        >
          {logoUrl && !broken ? (
            <LogoImg
              src={logoUrl}
              onError={() => setBroken(true)}
              wideHeight={64}
              className="h-full w-full border border-[var(--border)] object-contain"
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
        {showIcon && onIconUpload && (
          <div className="group/icon relative flex shrink-0 flex-col items-center gap-1">
            <button
              type="button"
              disabled={busy}
              onClick={() => iconFile.current?.click()}
              title="Square icon for cards"
              aria-label={iconUrl ? "Replace card icon" : "Upload card icon"}
              className="h-10 w-10 overflow-hidden rounded-[10px] disabled:opacity-60"
            >
              {iconUrl ? (
                <LogoImg src={iconUrl} className="h-full w-full rounded-[10px] border border-[var(--border)] object-contain" />
              ) : (
                <span className="flex h-full w-full items-center justify-center rounded-[10px] border-[1.5px] border-dashed border-[var(--overlay-12)] text-[var(--text-muted)] hover:border-metatron-accent">
                  +
                </span>
              )}
            </button>
            <span className="font-mono text-[9px] uppercase tracking-[0.12em] text-[var(--text-muted)]">Card icon</span>
            {iconUrl && onIconRemove && (
              <button
                type="button"
                disabled={busy}
                onClick={() => void run(onIconRemove)}
                aria-label="Remove card icon"
                className="absolute -right-1.5 -top-1.5 hidden h-4 w-4 items-center justify-center rounded-full bg-[var(--bg-card)] text-[10px] leading-none text-[var(--text-muted)] ring-1 ring-[var(--border)] hover:text-[var(--text)] group-hover/icon:flex"
              >
                ×
              </button>
            )}
            <input
              ref={iconFile}
              type="file"
              accept="image/png,image/jpeg,image/webp"
              className="hidden"
              onChange={(e) => {
                const f = e.target.files?.[0];
                e.target.value = "";
                if (f) void run(() => onIconUpload(f));
              }}
            />
          </div>
        )}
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
            className="min-w-0 flex-1 rounded-[10px] border border-metatron-accent/60 bg-transparent px-2 py-1 font-serif text-[40px] font-normal leading-tight text-[var(--text)] outline-none"
          />
        ) : (
          <button
            type="button"
            onClick={() => {
              setDraft(name ?? "");
              setEditing(true);
            }}
            title="Edit name"
            className="min-w-0 truncate rounded-[10px] px-2 py-1 text-left font-serif text-[40px] font-normal leading-tight text-[var(--text)] hover:bg-[var(--overlay-4)]"
          >
            {shown}
          </button>
        )}
      </div>
      {onSubSave ? (
        <div className={wide ? "" : "pl-[88px]"}>
          <InlineEdit value={sub} placeholder={subPlaceholder} multiline className="line-clamp-2 max-w-2xl text-[15px] text-[var(--text-muted)]" onSave={onSubSave} />
        </div>
      ) : (
        sub && <p className="line-clamp-2 max-w-2xl text-[15px] text-[var(--text-muted)]">{sub}</p>
      )}
      {err && <p className="text-sm text-[var(--danger)]">{err}</p>}
    </header>
  );
}
