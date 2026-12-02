import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { api, unwrap } from "@/api/client";
import type { components } from "@/api/schema";

export type User = components["schemas"]["User"];
export type NewUser = components["schemas"]["NewUser"];

// One place for cache keys, so invalidation never uses a typo'd key
export const userKeys = {
  all: ["users"] as const,
};

export function useUsers() {
  return useQuery({
    queryKey: userKeys.all,
    queryFn: ({ signal }) => unwrap(api.GET("/api/v1/users", { signal })),
  });
}

export function useCreateUser() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (body: NewUser) => unwrap(api.POST("/api/v1/users", { body })),
    onSuccess: () => {
      // Marks the list stale → it refetches automatically
      queryClient.invalidateQueries({ queryKey: userKeys.all });
    },
  });
}
