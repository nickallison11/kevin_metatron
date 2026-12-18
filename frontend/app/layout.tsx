import "./globals.css";
import AppShell from "@/components/AppShell";
import { Geist, Geist_Mono, Instrument_Serif } from "next/font/google";
import type { Metadata } from "next";
import type { ReactNode } from "react";

// Type (2026-12-18): Instrument Serif for headlines and card titles, Geist
// for everything you read, Geist Mono for labels and numbers.
const sans = Geist({
  subsets: ["latin"],
  variable: "--font-sans",
  display: "swap"
});

const mono = Geist_Mono({
  subsets: ["latin"],
  variable: "--font-mono",
  display: "swap"
});

const serif = Instrument_Serif({
  subsets: ["latin"],
  weight: "400",
  style: ["normal", "italic"],
  variable: "--font-serif",
  display: "swap"
});

export const metadata: Metadata = {
  title: "Kevin from metatron — the AI dealmaker for founders and investors",
  description:
    "Kevin from metatron matches founders with aligned investors and makes warm introductions.",
  icons: {
    icon: [{ url: "/favicon-icon.png", type: "image/png" }],
  },
};

export default function RootLayout({ children }: { children: ReactNode }) {
  return (
    <html lang="en" suppressHydrationWarning>
      <head>
        {/* Apply the saved theme before first paint so light mode doesn't flash dark. Mirrors AppShell. */}
        <script
          dangerouslySetInnerHTML={{
            __html: `try{var t=localStorage.getItem("metatron_theme");if(t==="light"||(t!=="dark"&&matchMedia("(prefers-color-scheme: light)").matches))document.documentElement.classList.add("light")}catch(e){}`,
          }}
        />
      </head>
      <body className={`${sans.variable} ${mono.variable} ${serif.variable} font-sans`}>
        <AppShell>
          {children}
        </AppShell>
      </body>
    </html>
  );
}
