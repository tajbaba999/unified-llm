import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { api, unwrap } from "@/api/client";
import type { components } from "@/api/schema";

export type User = components["schemas"]["User"];
export type NewUser = components["schemas"]["NewUser"];
export type UpdateUser = components["schemas"]["UpdateUser"];

// One place for cache keys, so invalidation never uses a typo'd key
export const userKeys = {
  all: ["users"] as const,
};

/** `enabled` lets callers without `users:read` skip the request (it would 403). */
export function useUsers(enabled = true) {
  return useQuery({
    queryKey: userKeys.all,
    queryFn: ({ signal }) => unwrap(api.GET("/api/v1/users", { signal })),
    enabled,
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

/** Change role and/or active status. Either change signs that user out everywhere. */
export function useUpdateUser() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ id, ...body }: UpdateUser & { id: number }) =>
      unwrap(api.PATCH("/api/v1/users/{id}", { params: { path: { id } }, body })),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: userKeys.all }),
  });
}
