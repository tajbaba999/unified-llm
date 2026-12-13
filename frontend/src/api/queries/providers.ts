import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { api, unwrap } from "@/api/client";
import type { components } from "@/api/schema";

export type Provider = components["schemas"]["Provider"];
export type NewProvider = components["schemas"]["NewProvider"];
export type UpdateProvider = components["schemas"]["UpdateProvider"];
export type ProviderKind = components["schemas"]["ProviderKind"];
export type ModelCheck = components["schemas"]["ModelCheck"];

export const providerKeys = {
  all: ["providers"] as const,
};

export function useProviders() {
  return useQuery({
    queryKey: providerKeys.all,
    queryFn: ({ signal }) => unwrap(api.GET("/api/v1/providers", { signal })),
  });
}

export function useCreateProvider() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (body: NewProvider) => unwrap(api.POST("/api/v1/providers", { body })),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: providerKeys.all }),
  });
}

export function useUpdateProvider() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ id, ...body }: UpdateProvider & { id: number }) =>
      unwrap(api.PATCH("/api/v1/providers/{id}", { params: { path: { id } }, body })),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: providerKeys.all }),
  });
}

export function useDeleteProvider() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (id: number) =>
      unwrap(api.DELETE("/api/v1/providers/{id}", { params: { path: { id } } })),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: providerKeys.all }),
  });
}

/** A tiny real request to each model on the provider */
export function useTestProvider() {
  return useMutation({
    mutationFn: (id: number) =>
      unwrap(api.POST("/api/v1/providers/{id}/test", { params: { path: { id } } })),
  });
}
