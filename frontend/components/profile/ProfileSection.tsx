import type { ReactNode } from "react";

// The building blocks both profile pages share: a titled card with Edit,
// and label / value rows inside it.

const cardBase = "scroll-mt-24 rounded-[var(--radius)] border bg-[var(--bg-card)] p-5 md:p-6 shadow-[var(--card-shadow)] flex flex-col gap-4";
export const editBtn =
  "inline-flex min-h-9 items-center justify-center rounded-[10px] border border-[var(--overlay-12)] px-3.5 text-[13px] font-medium text-[var(--text)] transition-colors hover:bg-[var(--overlay-4)] disabled:opacity-50";

export function ProfileSection({
  id,
  title,
  note,
  editing = false,
  onEdit,
  children,
}: {
  id?: string;
  title: string;
  /** Small muted text next to the title ("3 members"). */
  note?: ReactNode;
  editing?: boolean;
  onEdit?: () => void;
  children: ReactNode;
}) {
  return (
    <section id={id} className={`${cardBase} ${editing ? "border-metatron-accent/60 ring-4 ring-metatron-accent/10" : "border-[var(--border)]"}`}>
      <div className="flex min-h-9 items-center justify-between gap-3">
        <div className="flex min-w-0 items-baseline gap-2.5">
          <h2 className="text-[17px] font-semibold tracking-tight">{title}</h2>
          {note && <span className="text-[13px] text-[var(--text-muted)]">{note}</span>}
        </div>
        {onEdit && !editing && (
          <button type="button" onClick={onEdit} className={editBtn} aria-label={`Edit ${title}`}>
            Edit
          </button>
        )}
      </div>
      {children}
    </section>
  );
}

export function Rows({ children }: { children: ReactNode }) {
  return <div className="-my-1 flex flex-col divide-y divide-[var(--border)]">{children}</div>;
}

export function Row({ label, stacked = false, children }: { label: string; stacked?: boolean; children: ReactNode }) {
  if (stacked) {
    return (
      <div className="flex flex-col gap-1.5 py-3">
        <span className="text-xs text-[var(--text-muted)]">{label}</span>
        <div className="min-w-0 text-[15px]">{children}</div>
      </div>
    );
  }
  return (
    <div className="flex flex-wrap items-baseline gap-x-6 gap-y-1.5 py-3.5">
      <span className="w-36 shrink-0 text-[13px] text-[var(--text-muted)]">{label}</span>
      <div className="min-w-0 flex-[1_1_260px] text-[15px] leading-relaxed">{children}</div>
    </div>
  );
}

/** A value that isn't filled in yet: one click opens the editor. */
export function Missing({ onClick, children = "Add" }: { onClick?: () => void; children?: ReactNode }) {
  return onClick ? (
    <button type="button" onClick={onClick} className="w-fit self-start text-left text-sm font-medium text-[var(--warn)] hover:underline">
      {children}
    </button>
  ) : (
    <span className="text-sm text-[var(--text-muted)]">Not set</span>
  );
}

export function Pill({ accent = false, children }: { accent?: boolean; children: ReactNode }) {
  return (
    <span className={`rounded-full px-3 py-1 text-[13px] ${accent ? "bg-metatron-accent/15 text-[var(--accent-fg)]" : "bg-[var(--overlay-6)] text-[var(--text)]"}`}>{children}</span>
  );
}

export const prose = "whitespace-pre-line text-[15px] leading-relaxed text-[var(--text)] opacity-90";
