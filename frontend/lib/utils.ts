import { clsx, type ClassValue } from "clsx";
import { twMerge } from "tailwind-merge";

export function cn(...inputs: ClassValue[]) {
  return twMerge(clsx(inputs));
}

/** 1000000 → "$1M", 250000 → "$250K", 1500000 → "$1.5M". */
export function money(n: number): string {
  if (n >= 1_000_000) {
    const m = n / 1_000_000;
    return `$${Number.isInteger(m) ? m : m.toFixed(1)}M`;
  }
  if (n >= 1_000) return `$${Math.round(n / 1_000)}K`;
  return `$${n}`;
}

/** "$1M–$5M", "From $250K", "Up to $2M"; null when neither end is set. */
export function chequeRange(min?: number | null, max?: number | null): string | null {
  if (min != null && max != null) return min === max ? money(min) : `${money(min)}–${money(max)}`;
  if (min != null) return `From ${money(min)}`;
  if (max != null) return `Up to ${money(max)}`;
  return null;
}
