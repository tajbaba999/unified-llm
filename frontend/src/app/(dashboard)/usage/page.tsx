"use client";

import { NoAccess } from "@/components/no-access";
import { useCan } from "@/lib/permissions";

export default function UsagePage() {
  if (!useCan("usage:read:own")) return <NoAccess />;

  return (
    <div className="space-y-2">
      <h1 className="text-2xl font-semibold">Usage</h1>
      <p className="text-muted-foreground">Token and cost tracking is coming soon.</p>
    </div>
  );
}
