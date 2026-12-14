"use client";

import SubscriptionInvoiceView from "@/components/SubscriptionInvoiceView";
import { useAuth } from "@/lib/auth";
import { useParams } from "next/navigation";
import MetatronLoader from "@/components/MetatronLoader";

export default function InvestorInvoicePage() {
  const { token, loading } = useAuth("INVESTOR");
  const params = useParams();
  const id = typeof params?.id === "string" ? params.id : "";

  if (loading) {
    return (
      <div className="flex min-h-[calc(100vh-72px)] items-center justify-center">
        <MetatronLoader />
      </div>
    );
  }

  if (!token) return null;

  return (
    <SubscriptionInvoiceView
      token={token}
      invoiceId={id}
      settingsHref="/investor/settings/subscription"
    />
  );
}
