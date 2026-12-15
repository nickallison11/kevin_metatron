// Local development only: passes the browser's API calls through this dev
// server to the remote dev API. The API's sign-in cookie (SameSite=Strict,
// Path=/auth) is never sent from localhost to dev-api.metatron.id, so without
// this every local session ended when the 20-minute access token ran out.
// Through here the cookie is first-party: it is stored for /dev-api/auth on
// this host and forwarded to the API on refresh. Outside `next dev` it 404s.

import type { NextRequest } from "next/server";

export const dynamic = "force-dynamic";

const UPSTREAM = process.env.NEXT_PUBLIC_API_BASE_URL ?? "";
const DROP_REQUEST = new Set(["host", "connection", "content-length", "accept-encoding", "origin", "referer"]);
/** The API only reads the sign-in cookie from allowed origins; localhost:3000 is one. */
const ORIGIN = "http://localhost:3000";
const DROP_RESPONSE = new Set(["content-encoding", "content-length", "transfer-encoding", "connection", "set-cookie"]);

/** Moves the API's cookie onto this host: /auth -> /dev-api/auth, no Secure (plain http on the LAN), no Domain. */
function localCookie(c: string): string {
  return c
    .split(";")
    .map((p) => p.trim())
    .filter((p) => !/^secure$/i.test(p) && !/^domain=/i.test(p))
    .map((p) => (/^path=/i.test(p) ? `Path=/dev-api${p.slice(5).startsWith("/") ? p.slice(5) : `/${p.slice(5)}`}` : p))
    .join("; ");
}

async function pass(req: NextRequest, { params }: { params: Promise<{ path: string[] }> }) {
  if (process.env.NODE_ENV !== "development" || !/^https?:\/\//.test(UPSTREAM)) {
    return new Response("Not found", { status: 404 });
  }
  const { path } = await params;
  const url = `${UPSTREAM.replace(/\/$/, "")}/${path.map(encodeURIComponent).join("/")}${req.nextUrl.search}`;

  const headers = new Headers();
  req.headers.forEach((v, k) => {
    if (!DROP_REQUEST.has(k.toLowerCase())) headers.set(k, v);
  });
  headers.set("origin", ORIGIN);
  const hasBody = !["GET", "HEAD"].includes(req.method);
  const res = await fetch(url, {
    method: req.method,
    headers,
    body: hasBody ? await req.arrayBuffer() : undefined,
    redirect: "manual",
  });

  const out = new Headers();
  res.headers.forEach((v, k) => {
    if (!DROP_RESPONSE.has(k.toLowerCase())) out.set(k, v);
  });
  for (const c of res.headers.getSetCookie()) out.append("set-cookie", localCookie(c));
  return new Response(req.method === "HEAD" ? null : await res.arrayBuffer(), { status: res.status, statusText: res.statusText, headers: out });
}

export { pass as GET, pass as POST, pass as PUT, pass as PATCH, pass as DELETE, pass as HEAD };
