import { API_BASE } from "@/lib/api";

/**
 * GET with sharing: identical requests made at the same time (the account
 * menu, the dashboard and React's double effects in dev) share one network
 * call, and its answer is reused for a moment. Kept short so a page that
 * reloads after an action still gets fresh data.
 * Returns the parsed JSON, or null on any error.
 */
const REUSE_MS = 2000;
const entries = new Map<string, { at: number; promise: Promise<unknown> }>();

export function getCached<T>(path: string, token?: string | null, reuseMs = REUSE_MS): Promise<T | null> {
  const key = `${token ?? ""} ${path}`;
  const now = Date.now();
  const hit = entries.get(key);
  if (hit && now - hit.at < reuseMs) return hit.promise as Promise<T | null>;
  const promise = fetch(`${API_BASE}${path}`, token ? { headers: { Authorization: `Bearer ${token}` } } : undefined)
    .then((r) => (r.ok ? (r.json() as Promise<T>) : null))
    .catch(() => null);
  entries.set(key, { at: now, promise });
  return promise;
}
