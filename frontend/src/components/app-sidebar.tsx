"use client";

import { useState } from "react";
import Image from "next/image";
import Link from "next/link";
import { usePathname } from "next/navigation";
import {
  Boxes,
  Building2,
  ChartLine,
  ChevronsUpDown,
  History,
  House,
  KeyRound,
  LockKeyhole,
  LogOut,
  MessagesSquare,
  ScrollText,
  Server,
  Settings,
  ShieldCheck,
  Users,
  type LucideIcon,
} from "lucide-react";
import { useLogout, type Me, type Permission } from "@/api/queries/auth";
import { ChangePasswordDialog } from "@/components/change-password-dialog";
import { Badge } from "@/components/ui/badge";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import {
  Sidebar,
  SidebarContent,
  SidebarFooter,
  SidebarGroup,
  SidebarGroupContent,
  SidebarHeader,
  SidebarMenu,
  SidebarMenuButton,
  SidebarMenuItem,
} from "@/components/ui/sidebar";
import { canAny, roleLabel } from "@/lib/permissions";

type NavItem = {
  title: string;
  href: string;
  icon: LucideIcon;
  /** Shown when the user has any of these; omitted = everyone */
  anyOf?: Permission[];
  /** Custom predicate, for things permissions alone don't decide (e.g. team membership) */
  show?: (me: Me) => boolean;
};

const nav: NavItem[] = [
  { title: "Home", href: "/", icon: House },
  { title: "Playground", href: "/playground", icon: MessagesSquare },
  { title: "Usage", href: "/usage", icon: ChartLine, anyOf: ["usage:read:own"] },
  { title: "Logs", href: "/logs", icon: ScrollText, anyOf: ["usage:read:own"] },
  { title: "API keys", href: "/keys", icon: KeyRound, anyOf: ["keys:read:own", "keys:read:all"] },
  // Team admins and members see their own teams even without the global teams:read.
  { title: "Teams", href: "/teams", icon: Building2, show: (me) => canAny(me, ["teams:read"]) || me.teams.length > 0 },
  { title: "Users", href: "/users", icon: Users, anyOf: ["users:read"] },
  { title: "Models", href: "/models", icon: Boxes, anyOf: ["settings:read"] },
  { title: "Providers", href: "/providers", icon: Server, anyOf: ["settings:read"] },
  { title: "Guardrails", href: "/guardrails", icon: ShieldCheck, anyOf: ["settings:read"] },
  { title: "Settings", href: "/settings", icon: Settings, anyOf: ["settings:read"] },
  { title: "Audit log", href: "/audit", icon: History, anyOf: ["audit:read"] },
];

export function AppSidebar({ me }: { me: Me }) {
  const pathname = usePathname();
  const items = nav.filter((item) =>
    item.show ? item.show(me) : !item.anyOf || canAny(me, item.anyOf),
  );

  return (
    <Sidebar>
      <SidebarHeader>
        <Link href="/" className="flex items-center gap-2 px-2 py-1.5 font-semibold">
          <Image src="/logo.png" alt="" width={338} height={178} className="h-6 w-auto dark:hidden" />
          <Image src="/logo-dark.png" alt="" width={338} height={178} className="hidden h-6 w-auto dark:block" />
          Unified LLM
        </Link>
      </SidebarHeader>
      <SidebarContent>
        <SidebarGroup>
          <SidebarGroupContent>
            <SidebarMenu>
              {items.map((item) => (
                <SidebarMenuItem key={item.href}>
                  <SidebarMenuButton
                    isActive={item.href === "/" ? pathname === "/" : pathname.startsWith(item.href)}
                    render={<Link href={item.href} />}
                  >
                    <item.icon />
                    {item.title}
                  </SidebarMenuButton>
                </SidebarMenuItem>
              ))}
            </SidebarMenu>
          </SidebarGroupContent>
        </SidebarGroup>
      </SidebarContent>
      <SidebarFooter>
        <UserMenu me={me} />
      </SidebarFooter>
    </Sidebar>
  );
}

function UserMenu({ me }: { me: Me }) {
  const [changingPassword, setChangingPassword] = useState(false);
  const logout = useLogout();

  return (
    <SidebarMenu>
      <SidebarMenuItem>
        <DropdownMenu>
          <DropdownMenuTrigger render={<SidebarMenuButton size="lg" />}>
            <div className="grid flex-1 text-left text-sm leading-tight">
              <span className="truncate font-medium">{me.name}</span>
              <span className="truncate text-xs text-muted-foreground">{me.email}</span>
            </div>
            <Badge variant="secondary">{roleLabel(me.role)}</Badge>
            <ChevronsUpDown className="size-4" />
          </DropdownMenuTrigger>
          <DropdownMenuContent side="top" align="start" className="min-w-56">
            <DropdownMenuGroup>
              <DropdownMenuLabel>{me.email}</DropdownMenuLabel>
            </DropdownMenuGroup>
            <DropdownMenuSeparator />
            <DropdownMenuItem onClick={() => setChangingPassword(true)}>
              <LockKeyhole />
              Change password
            </DropdownMenuItem>
            <DropdownMenuItem
              onClick={() =>
                // Full page load: no state from this session survives
                logout.mutate(undefined, { onSettled: () => window.location.replace("/login") })
              }
            >
              <LogOut />
              Log out
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
        <ChangePasswordDialog open={changingPassword} onOpenChange={setChangingPassword} />
      </SidebarMenuItem>
    </SidebarMenu>
  );
}
