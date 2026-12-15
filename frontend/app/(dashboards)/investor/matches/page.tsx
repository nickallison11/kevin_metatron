import { redirect } from "next/navigation";

// The Matches page was removed (2026-12-13): Kevin's picks are Browse with
// "Your matches" on, requests and intros are on the dashboard. Old links in
// emails and messages land in the right place.
export default async function MatchesRedirect({ searchParams }: { searchParams: Promise<Record<string, string | undefined>> }) {
  const q = await searchParams;
  const id = q.focus || q.match;
  if (id) redirect(`/investor?match=${encodeURIComponent(id)}`);
  if (q.tab === "requests" || q.tab === "intros") redirect("/investor#requests");
  if (q.tab === "sent") redirect("/investor#deals");
  redirect("/investor/startups?mine=1");
}
