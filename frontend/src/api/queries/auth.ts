import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { api, ApiError, unwrap } from "@/api/client";
import type { components } from "@/api/schema";

export type Me = components["schemas"]["Me"];
export type Role = components["schemas"]["Role"];
export type Permission = components["schemas"]["Permission"];
export type LoginRequest = components["schemas"]["LoginRequest"];
export type ChangePassword = components["schemas"]["ChangePassword"];

export const meKey = ["auth", "me"] as const;

/** The signed-in user (with their permissions), or `null` when signed out. */
export function useMe() {
  return useQuery({
    queryKey: meKey,
    queryFn: async ({ signal }): Promise<Me | null> => {
      try {
        return await unwrap(api.GET("/api/v1/auth/me", { signal }));
      } catch (error) {
        if (error instanceof ApiError && error.status === 401) return null;
        throw error;
      }
    },
  });
}

/** Whether single sign-on is set up (the sign-in page enables its button). */
export function useSsoStatus() {
  return useQuery({
    queryKey: ["auth", "sso"] as const,
    queryFn: ({ signal }) => unwrap(api.GET("/api/v1/auth/sso", { signal })),
    staleTime: Infinity,
  });
}

export function useLogin() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (body: LoginRequest) =>
      unwrap(api.POST("/api/v1/auth/login", { body })),
    // Login only sets the session cookie (204, no body): load who we are from /auth/me.
    onSuccess: () => queryClient.invalidateQueries({ queryKey: meKey }),
  });
}

export function useLogout() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: () => unwrap(api.POST("/api/v1/auth/logout")),
    // Even if the request failed, nothing cached may outlive the session
    onSettled: () => queryClient.clear(),
  });
}

export function useChangePassword() {
  return useMutation({
    mutationFn: (body: ChangePassword) =>
      unwrap(api.POST("/api/v1/auth/change-password", { body })),
  });
}
