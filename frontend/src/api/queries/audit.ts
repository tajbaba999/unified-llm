import { useInfiniteQuery } from "@tanstack/react-query";
import { api, unwrap } from "@/api/client";
import type { components } from "@/api/schema";

export type AuditEntry = components["schemas"]["AuditEntry"];

/** Changes made through the admin API, newest first, a page at a time. */
export function useAuditLog(kind?: string) {
  return useInfiniteQuery({
    queryKey: ["audit", kind] as const,
    queryFn: ({ pageParam, signal }) =>
      unwrap(
        api.GET("/api/v1/audit", { params: { query: { kind, before: pageParam } }, signal }),
      ),
    initialPageParam: undefined as number | undefined,
    getNextPageParam: (page) => page.next_before ?? undefined,
  });
}
