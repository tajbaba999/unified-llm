import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { api, unwrap } from "@/api/client";
import type { components } from "@/api/schema";

export type Guardrail = components["schemas"]["Guardrail"];
export type NewGuardrail = components["schemas"]["NewGuardrail"];
export type UpdateGuardrail = components["schemas"]["UpdateGuardrail"];
export type GuardrailConfig = components["schemas"]["GuardrailConfig"];
export type PiiEntity = components["schemas"]["PiiEntity"];
export type GuardrailAction = components["schemas"]["Action"];

export const guardrailKeys = {
  all: ["guardrails"] as const,
};

export function useGuardrails(enabled = true) {
  return useQuery({
    queryKey: guardrailKeys.all,
    queryFn: ({ signal }) => unwrap(api.GET("/api/v1/guardrails", { signal })),
    enabled,
  });
}

export function useCreateGuardrail() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (body: NewGuardrail) => unwrap(api.POST("/api/v1/guardrails", { body })),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: guardrailKeys.all }),
  });
}

export function useUpdateGuardrail() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ id, ...body }: UpdateGuardrail & { id: number }) =>
      unwrap(api.PATCH("/api/v1/guardrails/{id}", { params: { path: { id } }, body })),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: guardrailKeys.all }),
  });
}

export function useDeleteGuardrail() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (id: number) =>
      unwrap(api.DELETE("/api/v1/guardrails/{id}", { params: { path: { id } } })),
    // Keys and teams that listed it no longer do
    onSuccess: () =>
      Promise.all(
        [guardrailKeys.all, ["keys"], ["teams"]].map((queryKey) =>
          queryClient.invalidateQueries({ queryKey }),
        ),
      ),
  });
}
