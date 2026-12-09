import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { api, unwrap } from "@/api/client";
import type { components } from "@/api/schema";

export type LlmModel = components["schemas"]["LlmModel"];
export type NewLlmModel = components["schemas"]["NewLlmModel"];
export type UpdateLlmModel = components["schemas"]["UpdateLlmModel"];

export const modelKeys = {
  all: ["models"] as const,
};

/** The admin model catalog (not the OpenAI-compatible `/v1/models` list). */
export function useModels() {
  return useQuery({
    queryKey: modelKeys.all,
    queryFn: ({ signal }) => unwrap(api.GET("/api/v1/models", { signal })),
  });
}

export function useCreateModel() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (body: NewLlmModel) => unwrap(api.POST("/api/v1/models", { body })),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: modelKeys.all }),
  });
}

export function useUpdateModel() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ id, ...body }: UpdateLlmModel & { id: number }) =>
      unwrap(api.PATCH("/api/v1/models/{id}", { params: { path: { id } }, body })),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: modelKeys.all }),
  });
}

export function useDeleteModel() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (id: number) =>
      unwrap(api.DELETE("/api/v1/models/{id}", { params: { path: { id } } })),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: modelKeys.all }),
  });
}
