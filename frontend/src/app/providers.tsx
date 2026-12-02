"use client";

import { useState, type ReactNode } from "react";
import {
  MutationCache,
  QueryCache,
  QueryClient,
  QueryClientProvider,
} from "@tanstack/react-query";
import { ReactQueryDevtools } from "@tanstack/react-query-devtools";
import { ThemeProvider } from "next-themes";
import { ApiError } from "@/api/client";
import { meKey } from "@/api/queries/auth";
import { Toaster } from "@/components/ui/sonner";
import { TooltipProvider } from "@/components/ui/tooltip";

export default function Providers({ children }: { children: ReactNode }) {
  // useState → one QueryClient per browser tab, not shared between users on the server
  const [queryClient] = useState(() => {
    // Any 401 means the session is gone (expired, signed out elsewhere, user deactivated):
    // forget the user, and the dashboard layout sends them to /login.
    const onError = (error: unknown) => {
      if (error instanceof ApiError && error.status === 401) {
        client.setQueryData(meKey, null);
      }
    };
    const client = new QueryClient({
      queryCache: new QueryCache({ onError }),
      mutationCache: new MutationCache({ onError }),
      defaultOptions: {
        queries: {
          staleTime: 30_000, // reuse cached data for 30s before refetching
          // Retry network errors and 5xx; never retry 4xx (401, 404, 409…)
          retry: (failureCount, error) =>
            !(error instanceof ApiError && error.status < 500) &&
            failureCount < 3,
        },
      },
    });
    return client;
  });

  return (
    <ThemeProvider
      attribute="class"
      defaultTheme="system"
      enableSystem
      disableTransitionOnChange
    >
      <QueryClientProvider client={queryClient}>
        <TooltipProvider>{children}</TooltipProvider>
        <Toaster />
        <ReactQueryDevtools initialIsOpen={false} />
      </QueryClientProvider>
    </ThemeProvider>
  );
}
