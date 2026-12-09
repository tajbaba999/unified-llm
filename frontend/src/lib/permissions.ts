"use client";

import type { ReactNode } from "react";
import { useMe, type Me, type Permission, type Role } from "@/api/queries/auth";

// Permissions come from the server (`/auth/me`). Nothing here knows which role has which.

// Display names only; what each role may do is decided by the server's permissions.
export const roleLabels: Record<Role, string> = {
  proxy_admin: "Admin",
  proxy_admin_viewer: "Admin · read-only",
  internal_user: "User",
  internal_user_viewer: "User · read-only",
};

export function roleLabel(role: Role) {
  return roleLabels[role] ?? role;
}

export function canAny(me: Me | null | undefined, permissions: Permission[]) {
  return !!me && permissions.some((p) => me.permissions.includes(p));
}

export function useCan(permission: Permission) {
  return canAny(useMe().data, [permission]);
}

export function useCanAny(...permissions: Permission[]) {
  return canAny(useMe().data, permissions);
}

/** Renders `children` only when the signed-in user has `permission`. */
export function Can({
  permission,
  children,
}: {
  permission: Permission;
  children: ReactNode;
}) {
  return useCan(permission) ? children : null;
}
