"use client";

import type { ReactNode } from "react";
import { useMe, type Me, type Permission } from "@/api/queries/auth";

// Permissions come from the server (`/auth/me`). Nothing here knows which role has which.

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
