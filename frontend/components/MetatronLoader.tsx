"use client";

/**
 * Loading state (chosen by Nick 2026-12-14): the metatron logo with
 * "Loading" and a thin sliding line beside it. `compact` is the smaller
 * version for spots inside cards and lists.
 */
const LOGO = "/metatron-logo.png";

export default function MetatronLoader({ compact = false, label = "Loading" }: { compact?: boolean; label?: string }) {
  const w = compact ? 26 : 40;
  const h = Math.round((w * 288) / 253);
  return (
    <div role="status" aria-live="polite" className={`mtl flex w-full items-center justify-center ${compact ? "py-3" : "py-10"}`}>
      <style>{CSS}</style>
      <div className={`flex items-center ${compact ? "gap-3" : "gap-4"}`}>
        {/* eslint-disable-next-line @next/next/no-img-element */}
        <img src={LOGO} alt="" width={w} height={h} className="block shrink-0" style={{ width: w, height: h }} />
        <div className={`flex flex-col ${compact ? "gap-1.5" : "gap-2.5"}`}>
          <span className={`mtl-label font-mono uppercase text-[var(--text-muted)] ${compact ? "text-[10px] tracking-[0.28em]" : "text-[11px] tracking-[0.32em]"}`}>
            {label}
          </span>
          <div className="relative h-px w-full overflow-hidden bg-[var(--overlay-8)]">
            <span className="mtl-seg absolute inset-y-0 left-0 w-1/3 bg-[var(--accent)]" />
          </div>
        </div>
      </div>
    </div>
  );
}

const CSS = `
.mtl-label { animation: mtl-fade 2.4s ease-in-out infinite; }
@keyframes mtl-fade { 0%,100% { opacity: .55; } 50% { opacity: 1; } }
.mtl-seg { animation: mtl-slide 1.3s cubic-bezier(.65,0,.35,1) infinite; }
@keyframes mtl-slide { from { transform: translateX(-100%); } to { transform: translateX(300%); } }
@media (prefers-reduced-motion: reduce) {
  .mtl-label, .mtl-seg { animation: none; }
  .mtl-seg { width: 100%; opacity: .5; }
}
`;
