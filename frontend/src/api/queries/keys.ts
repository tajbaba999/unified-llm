import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { api, unwrap } from "@/api/client";
import type { components } from "@/api/schema";

export type ApiKey = components["schemas"]["ApiKey"];
export type NewApiKey = components["schemas"]["NewApiKey"];
export type UpdateApiKey = components["schemas"]["UpdateApiKey"];
export type CreatedApiKey = components["schemas"]["CreatedApiKey"];

export const keyKeys = {
  all: ["keys"] as const,
};

/** Everyone's keys with `keys:read:all`, otherwise your own and your teams' (the server decides). */
export function useKeys() {
  return useQuery({
    queryKey: keyKeys.all,
    queryFn: ({ signal }) => unwrap(api.GET("/api/v1/keys", { signal })),
  });
}

/** Resolves with the full key, which the server returns only this once. */
export function useCreateKey() {
  const queryClient = useQueryClient();
  return useMutation({
    gcTime: 0, // drop the response (it holds the full key) as soon as the dialog lets go of it
    mutationFn: (body: NewApiKey) => unwrap(api.POST("/api/v1/keys", { body })),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: keyKeys.all }),
  });
}

export function useUpdateKey() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ id, ...body }: UpdateApiKey & { id: number }) =>
      unwrap(api.PATCH("/api/v1/keys/{id}", { params: { path: { id } }, body })),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: keyKeys.all }),
  });
}

export function useDeleteKey() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (id: number) =>
      unwrap(api.DELETE("/api/v1/keys/{id}", { params: { path: { id } } })),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: keyKeys.all }),
  });
}

/** Block a key (reversible) or unblock it. Anything using a blocked key stops at once. */
export function useSetKeyBlocked() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ id, blocked }: { id: number; blocked: boolean }) =>
      unwrap(
        api.POST(blocked ? "/api/v1/keys/{id}/block" : "/api/v1/keys/{id}/unblock", {
          params: { path: { id } },
        }),
      ),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: keyKeys.all }),
  });
}
