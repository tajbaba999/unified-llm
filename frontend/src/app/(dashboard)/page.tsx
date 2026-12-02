"use client";

import { useMe } from "@/api/queries/auth";
import { Badge } from "@/components/ui/badge";

export default function HomePage() {
  const { data: me } = useMe();

  return (
    <div className="space-y-2">
      <h1 className="text-2xl font-semibold">Welcome, {me?.name}</h1>
      <p className="text-muted-foreground">
        You&apos;re signed in as{" "}
        <Badge variant="secondary" className="capitalize">
          {me?.role}
        </Badge>
        . Use the sidebar to get around.
      </p>
    </div>
  );
}
