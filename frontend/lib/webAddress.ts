/** A web address as people type it, ready to be a link: "acme.com" → "https://acme.com". */
export function webHref(v: string): string {
  const s = v.trim();
  return /^https?:\/\//i.test(s) ? s : `https://${s.replace(/^\/+/, "")}`;
}
