"use client";

import { useEffect } from "react";
import { Button } from "@/components/ui/button";

/** A page that crashed: the sidebar stays, so the rest of the app still works */
export default function PageError({ error, retry }: { error: unknown; retry: () => void }) {
  useEffect(() => console.error(error), [error]);
  return (
    <div className="flex flex-col items-center gap-3 py-20 text-center">
      <h2 className="text-lg font-semibold">This page hit a problem</h2>
      <p className="max-w-md text-sm text-muted-foreground">
        {error instanceof Error && error.message
          ? error.message
          : "Something went wrong while showing it."}
      </p>
      <Button variant="outline" onClick={() => retry()}>
        Try again
      </Button>
    </div>
  );
}
