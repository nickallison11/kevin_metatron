import { redirect } from "next/navigation";

// The web app is browse + settings (2026-12-12): the old dashboard home is
// gone; matches and intros happen with Kevin and on match pages.
export default function Home() {
  redirect("/connector/startups");
}
