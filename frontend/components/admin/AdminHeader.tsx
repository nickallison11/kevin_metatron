import type { ReactNode } from "react";

/** Page title row shared by the admin pages. */
export default function AdminHeader({ title, action }: { title: string; action?: ReactNode }) {
  return (
    <header className="flex flex-wrap items-end justify-between gap-4 border-b border-[var(--border)] px-6 pb-5 pt-7 md:px-10">
      <div>
        <p className="mb-1 font-mono text-[10px] uppercase tracking-[0.16em] text-[var(--text-muted)]">Admin</p>
        <h1 className="text-xl font-semibold tracking-tight text-[var(--text)]">{title}</h1>
      </div>
      {action}
    </header>
  );
}
