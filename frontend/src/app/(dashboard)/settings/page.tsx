"use client";

import { NoAccess } from "@/components/no-access";
import { useCan } from "@/lib/permissions";

export default function SettingsPage() {
  if (!useCan("settings:write")) return <NoAccess />;

  return (
    <div className="space-y-2">
      <h1 className="text-2xl font-semibold">Settings</h1>
      <p className="text-muted-foreground">Gateway settings are coming soon.</p>
    </div>
  );
}
