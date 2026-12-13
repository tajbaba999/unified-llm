import { useInfiniteQuery, useQuery } from "@tanstack/react-query";
import { api, unwrap } from "@/api/client";
import type { components, paths } from "@/api/schema";

export type Analytics = components["schemas"]["Analytics"];
export type DailyPoint = components["schemas"]["DailyPoint"];
export type ModelUsage = components["schemas"]["ModelUsage"];
export type LogEntry = components["schemas"]["LogEntry"];
export type LogDetail = components["schemas"]["LogDetail"];
export type LogFilters = Omit<
  NonNullable<paths["/api/v1/usage/logs"]["get"]["parameters"]["query"]>,
  "before" | "limit"
>;

/** Request/spend analytics from the server's request log. Scoped by permission server-side:
 *  admins see everyone, everyone else sees only their own. */
export function useAnalytics(days: number) {
  return useQuery({
    queryKey: ["analytics", days] as const,
    queryFn: ({ signal }) =>
      unwrap(api.GET("/api/v1/usage/analytics", { params: { query: { days } }, signal })),
  });
}

/** The request log, newest first, a page at a time. Scoped server-side like analytics. */
export function useLogs(filters: LogFilters) {
  return useInfiniteQuery({
    queryKey: ["logs", filters] as const,
    queryFn: ({ pageParam, signal }) =>
      unwrap(
        api.GET("/api/v1/usage/logs", {
          params: { query: { ...filters, before: pageParam } },
          signal,
        }),
      ),
    initialPageParam: undefined as number | undefined,
    getNextPageParam: (page) => page.next_before ?? undefined,
  });
}

/** One request with its prompt and reply */
export function useLogDetail(id: number | null) {
  return useQuery({
    queryKey: ["logs", "detail", id] as const,
    queryFn: ({ signal }) =>
      unwrap(api.GET("/api/v1/usage/logs/{id}", { params: { path: { id: id! } }, signal })),
    enabled: id != null,
  });
}
