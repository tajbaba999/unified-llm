import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { api, unwrap } from "@/api/client";
import type { components } from "@/api/schema";

export type ApiKey = components["schemas"]["ApiKey"];

export const keyKeys = {
  all: ["keys"] as const,
};

/** Everyone's keys with `keys:read:all`, otherwise your own (the server decides). */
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
    mutationFn: (name: string) =>
      unwrap(api.POST("/api/v1/keys", { body: { name } })),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: keyKeys.all }),
  });
}

export function useRevokeKey() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (id: number) =>
      unwrap(api.DELETE("/api/v1/keys/{id}", { params: { path: { id } } })),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: keyKeys.all }),
  });
}
