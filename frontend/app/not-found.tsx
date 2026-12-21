import Link from "next/link";

// Shown for any address that doesn't exist. "/" sends signed-in users to their dashboard.
export default function NotFound() {
  return (
    <main className="relative z-10 flex min-h-[70vh] flex-col items-center justify-center gap-5 px-6 text-center">
      <span className="font-mono text-[12px] uppercase tracking-[0.14em] text-[var(--text-muted)]">404</span>
      <h1 className="text-[28px] font-semibold tracking-tight text-[var(--text)]">This page doesn&rsquo;t exist</h1>
      <Link
        href="/"
        className="inline-flex min-h-11 items-center justify-center rounded-xl bg-metatron-accent px-5 text-sm font-semibold text-white hover:bg-metatron-accent-hover"
      >
        Back to metatron
      </Link>
    </main>
  );
}
