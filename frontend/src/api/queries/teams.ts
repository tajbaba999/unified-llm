import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { api, unwrap } from "@/api/client";
import type { components } from "@/api/schema";

export type Team = components["schemas"]["Team"];
export type NewTeam = components["schemas"]["NewTeam"];
export type UpdateTeam = components["schemas"]["UpdateTeam"];
export type TeamMember = components["schemas"]["TeamMember"];
export type AddMember = components["schemas"]["AddMember"];
export type TeamRole = components["schemas"]["TeamRole"];

export const teamKeys = {
  all: ["teams"] as const,
  members: (id: number) => ["teams", id, "members"] as const,
};

/** Every team with `teams:read`, otherwise the ones you're on (the server decides). */
export function useTeams() {
  return useQuery({
    queryKey: teamKeys.all,
    queryFn: ({ signal }) => unwrap(api.GET("/api/v1/teams", { signal })),
  });
}

export function useCreateTeam() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (body: NewTeam) => unwrap(api.POST("/api/v1/teams", { body })),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: teamKeys.all }),
  });
}

export function useUpdateTeam() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ id, ...body }: UpdateTeam & { id: number }) =>
      unwrap(api.PATCH("/api/v1/teams/{id}", { params: { path: { id } }, body })),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: teamKeys.all }),
  });
}

export function useTeamMembers(teamId: number, enabled = true) {
  return useQuery({
    queryKey: teamKeys.members(teamId),
    queryFn: ({ signal }) =>
      unwrap(api.GET("/api/v1/teams/{id}/members", { params: { path: { id: teamId } }, signal })),
    enabled,
  });
}

export function useAddMember(teamId: number) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (body: AddMember) =>
      unwrap(api.POST("/api/v1/teams/{id}/members", { params: { path: { id: teamId } }, body })),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: teamKeys.members(teamId) }),
  });
}

export function useRemoveMember(teamId: number) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (userId: number) =>
      unwrap(
        api.DELETE("/api/v1/teams/{id}/members/{user_id}", {
          params: { path: { id: teamId, user_id: userId } },
        }),
      ),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: teamKeys.members(teamId) }),
  });
}
