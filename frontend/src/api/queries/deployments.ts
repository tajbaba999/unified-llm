import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { api, unwrap } from "@/api/client";
import type { components } from "@/api/schema";

export type Deployment = components["schemas"]["Deployment"];
export type NewDeployment = components["schemas"]["NewDeployment"];
export type UpdateDeployment = components["schemas"]["UpdateDeployment"];

export const deploymentKeys = {
  forModel: (modelId: number) => ["models", modelId, "deployments"] as const,
};

/** A model's backends. `enabled` lets callers skip the fetch until a dialog opens. */
export function useDeployments(modelId: number, enabled = true) {
  return useQuery({
    queryKey: deploymentKeys.forModel(modelId),
    queryFn: ({ signal }) =>
      unwrap(
        api.GET("/api/v1/models/{id}/deployments", {
          params: { path: { id: modelId } },
          signal,
        }),
      ),
    enabled,
  });
}

export function useCreateDeployment(modelId: number) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (body: NewDeployment) =>
      unwrap(
        api.POST("/api/v1/models/{id}/deployments", {
          params: { path: { id: modelId } },
          body,
        }),
      ),
    onSuccess: () =>
      queryClient.invalidateQueries({ queryKey: deploymentKeys.forModel(modelId) }),
  });
}

export function useUpdateDeployment(modelId: number) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ dep_id, ...body }: UpdateDeployment & { dep_id: number }) =>
      unwrap(
        api.PATCH("/api/v1/models/{id}/deployments/{dep_id}", {
          params: { path: { id: modelId, dep_id } },
          body,
        }),
      ),
    onSuccess: () =>
      queryClient.invalidateQueries({ queryKey: deploymentKeys.forModel(modelId) }),
  });
}

export function useDeleteDeployment(modelId: number) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (dep_id: number) =>
      unwrap(
        api.DELETE("/api/v1/models/{id}/deployments/{dep_id}", {
          params: { path: { id: modelId, dep_id } },
        }),
      ),
    onSuccess: () =>
      queryClient.invalidateQueries({ queryKey: deploymentKeys.forModel(modelId) }),
  });
}
