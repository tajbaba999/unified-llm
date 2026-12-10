import { useQuery } from "@tanstack/react-query";
import { api, unwrap } from "@/api/client";
import type { components } from "@/api/schema";

export type Analytics = components["schemas"]["Analytics"];
export type DailyPoint = components["schemas"]["DailyPoint"];
export type ModelUsage = components["schemas"]["ModelUsage"];

/** Request/spend analytics from the server's request log. Scoped by permission server-side:
 *  admins see everyone, everyone else sees only their own. */
export function useAnalytics(days: number) {
  return useQuery({
    queryKey: ["analytics", days] as const,
    queryFn: ({ signal }) =>
      unwrap(api.GET("/api/v1/usage/analytics", { params: { query: { days } }, signal })),
  });
}
