"use client";

import { useState } from "react";
import Image from "next/image";
import Link from "next/link";
import { usePathname } from "next/navigation";
import {
  ChartLine,
  ChevronsUpDown,
  House,
  KeyRound,
  LockKeyhole,
  LogOut,
  Settings,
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
import { canAny } from "@/lib/permissions";

type NavItem = {
  title: string;
  href: string;
  icon: LucideIcon;
  /** Shown when the user has any of these; omitted = everyone */
  anyOf?: Permission[];
};

const nav: NavItem[] = [
  { title: "Home", href: "/", icon: House },
  { title: "API keys", href: "/keys", icon: KeyRound, anyOf: ["keys:read:own", "keys:read:all"] },
  { title: "Usage", href: "/usage", icon: ChartLine, anyOf: ["usage:read:own"] },
  { title: "Users", href: "/users", icon: Users, anyOf: ["users:read"] },
  { title: "Settings", href: "/settings", icon: Settings, anyOf: ["settings:write"] },
];

export function AppSidebar({ me }: { me: Me }) {
  const pathname = usePathname();
  const items = nav.filter((item) => !item.anyOf || canAny(me, item.anyOf));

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
            <Badge variant="secondary" className="capitalize">
              {me.role}
            </Badge>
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
