import { redirect } from "next/navigation";

// Deal Flow listed the same founders as Browse Startups; merged into it.
// Older emails link here with ?focus=<match id>: open that match.
export default async function InvestorDealFlowRedirect({ searchParams }: { searchParams: Promise<Record<string, string | undefined>> }) {
  const { focus } = await searchParams;
  if (focus) redirect(`/investor?match=${encodeURIComponent(focus)}`);
  redirect("/investor/startups");
}
