"use client";

import { useKeys } from "@/api/queries/keys";
import { useTeams } from "@/api/queries/teams";
import { useUsers } from "@/api/queries/users";
import { NoAccess } from "@/components/no-access";
import { SpendBudget } from "@/components/spend-budget";
import { UsageAnalytics } from "@/components/usage-charts";
import { Card, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Skeleton } from "@/components/ui/skeleton";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import { formatMoney } from "@/lib/format";
import { useCan } from "@/lib/permissions";

export default function UsagePage() {
  const seesAll = useCan("usage:read:all");
  if (!useCan("usage:read:own")) return <NoAccess />;
  return seesAll ? <AllUsage /> : <OwnUsage />;
}

function Stat({ label, value }: { label: string; value: string }) {
  return (
    <Card>
      <CardHeader>
        <CardDescription>{label}</CardDescription>
        <CardTitle className="text-2xl tabular-nums">{value}</CardTitle>
      </CardHeader>
    </Card>
  );
}

function Header() {
  return (
    <div>
      <h1 className="text-2xl font-semibold">Usage</h1>
      <p className="text-sm text-muted-foreground">
        Spend so far against the budgets set on users, teams and keys.
      </p>
    </div>
  );
}

function AllUsage() {
  const users = useUsers();
  const teams = useTeams();
  const keys = useKeys();

  if (users.isPending || teams.isPending || keys.isPending) {
    return (
      <div className="space-y-6">
        <Header />
        <Skeleton className="h-64 w-full" />
      </div>
    );
  }

  const userSpend = (users.data ?? []).reduce((sum, u) => sum + u.spend, 0);
  const teamSpend = (teams.data ?? []).reduce((sum, t) => sum + t.spend, 0);
  const topUsers = [...(users.data ?? [])].sort((a, b) => b.spend - a.spend);
  const topTeams = [...(teams.data ?? [])].sort((a, b) => b.spend - a.spend);

  return (
    <div className="space-y-6">
      <Header />
      <UsageAnalytics />
      <div className="grid gap-4 sm:grid-cols-3">
        <Stat label="Total user spend" value={formatMoney(userSpend)} />
        <Stat label="Total team spend" value={formatMoney(teamSpend)} />
        <Stat label="Active keys" value={String((keys.data ?? []).length)} />
      </div>

      <section className="space-y-3">
        <h2 className="text-lg font-semibold">Spend by user</h2>
        {topUsers.length === 0 ? (
          <p className="text-muted-foreground">No users yet.</p>
        ) : (
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>User</TableHead>
                <TableHead>Spend</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {topUsers.map((u) => (
                <TableRow key={u.id}>
                  <TableCell>
                    <div className="font-medium">{u.name}</div>
                    <div className="text-xs text-muted-foreground">{u.email}</div>
                  </TableCell>
                  <TableCell>
                    <SpendBudget spend={u.spend} max={u.max_budget} resetAt={u.budget_reset_at} />
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        )}
      </section>

      <section className="space-y-3">
        <h2 className="text-lg font-semibold">Spend by team</h2>
        {topTeams.length === 0 ? (
          <p className="text-muted-foreground">No teams yet.</p>
        ) : (
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>Team</TableHead>
                <TableHead>Spend</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {topTeams.map((t) => (
                <TableRow key={t.id}>
                  <TableCell className="font-medium">{t.name}</TableCell>
                  <TableCell>
                    <SpendBudget spend={t.spend} max={t.max_budget} resetAt={t.budget_reset_at} />
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        )}
      </section>
    </div>
  );
}

function OwnUsage() {
  const { data: keys, isPending } = useKeys();

  if (isPending) {
    return (
      <div className="space-y-6">
        <Header />
        <Skeleton className="h-48 w-full" />
      </div>
    );
  }

  const total = (keys ?? []).reduce((sum, k) => sum + k.spend, 0);

  return (
    <div className="space-y-6">
      <Header />
      <UsageAnalytics />
      <div className="grid gap-4 sm:grid-cols-2">
        <Stat label="Your total spend" value={formatMoney(total)} />
        <Stat label="Your keys" value={String((keys ?? []).length)} />
      </div>

      <section className="space-y-3">
        <h2 className="text-lg font-semibold">Spend by key</h2>
        {(keys ?? []).length === 0 ? (
          <p className="text-muted-foreground">No keys yet.</p>
        ) : (
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>Key</TableHead>
                <TableHead>Spend</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {[...(keys ?? [])]
                .sort((a, b) => b.spend - a.spend)
                .map((k) => (
                  <TableRow key={k.id}>
                    <TableCell className="font-medium">{k.name}</TableCell>
                    <TableCell>
                      <SpendBudget spend={k.spend} max={k.max_budget} resetAt={k.budget_reset_at} />
                    </TableCell>
                  </TableRow>
                ))}
            </TableBody>
          </Table>
        )}
      </section>
    </div>
  );
}
