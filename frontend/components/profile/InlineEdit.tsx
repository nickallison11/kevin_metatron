"use client";

import { useState } from "react";

/**
 * Text that turns into a text box when clicked. Enter or leaving the field
 * saves, Escape cancels. `onSave` returns an error message or null.
 */
export function InlineEdit({
  value,
  placeholder,
  className,
  multiline,
  href,
  onSave,
}: {
  value: string | null | undefined;
  placeholder: string;
  className?: string;
  multiline?: boolean;
  /** Makes the text a link; an "Edit" label on hover opens the text box. */
  href?: string | null;
  onSave: (v: string) => Promise<string | null>;
}) {
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState("");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);

  async function save() {
    setEditing(false);
    const v = draft.trim();
    if (v === (value ?? "").trim()) return;
    setBusy(true);
    setErr(await onSave(v));
    setBusy(false);
  }

  const box = "w-full rounded-[8px] border border-metatron-accent/60 bg-transparent px-1.5 py-0.5 outline-none";
  if (editing) {
    const common = {
      autoFocus: true,
      value: draft,
      onBlur: () => void save(),
      "aria-label": placeholder,
      className: `${box} ${className ?? ""}`,
    };
    return multiline ? (
      <textarea
        {...common}
        rows={2}
        onChange={(e) => setDraft(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter" && !e.shiftKey) {
            e.preventDefault();
            void save();
          }
          if (e.key === "Escape") setEditing(false);
        }}
      />
    ) : (
      <input
        {...common}
        onChange={(e) => setDraft(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter") void save();
          if (e.key === "Escape") setEditing(false);
        }}
      />
    );
  }
  const open = () => {
    setDraft(value ?? "");
    setEditing(true);
  };
  if (href && value) {
    return (
      <span className="group flex flex-col">
        <span className="flex items-baseline gap-2">
          <a href={href} target="_blank" rel="noreferrer" className={`hover:underline ${className ?? ""}`}>
            {value}
          </a>
          <button
            type="button"
            disabled={busy}
            onClick={open}
            className="text-xs text-[var(--text-muted)] opacity-0 transition-opacity hover:text-[var(--text)] focus:opacity-100 group-hover:opacity-100"
          >
            Edit
          </button>
        </span>
        {err && <span className="text-xs text-[var(--danger)]">{err}</span>}
      </span>
    );
  }
  return (
    <span className="flex flex-col">
      <button
        type="button"
        disabled={busy}
        title="Edit"
        onClick={open}
        className={`-mx-1.5 rounded-[8px] px-1.5 py-0.5 text-left hover:bg-[var(--overlay-4)] disabled:opacity-60 ${className ?? ""} ${value ? "" : "text-[var(--text-muted)] italic"}`}
      >
        {value || placeholder}
      </button>
      {err && <span className="text-xs text-[var(--danger)]">{err}</span>}
    </span>
  );
}
