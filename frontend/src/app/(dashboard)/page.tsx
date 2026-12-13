"use client";

import Link from "next/link";
import { MessagesSquare } from "lucide-react";
import { useMe } from "@/api/queries/auth";
import { useKeys } from "@/api/queries/keys";
import { useAnalytics } from "@/api/queries/usage";
import { Badge } from "@/components/ui/badge";
import { buttonVariants } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { AreaChart, count, SpendBars, Stat } from "@/components/usage-charts";
import { formatMoney } from "@/lib/format";
import { roleLabel, useCan, useCanAny } from "@/lib/permissions";

const DAY_MS = 24 * 60 * 60 * 1000;

export default function HomePage() {
  const { data: me } = useMe();
  const seesUsage = useCan("usage:read:own");
  const seesAll = useCan("usage:read:all");
  const seesKeys = useCanAny("keys:read:own", "keys:read:all");

  return (
    <div className="space-y-6">
      <div className="flex flex-wrap items-start justify-between gap-4">
        <div>
          <h1 className="text-2xl font-semibold">Welcome, {me?.name}</h1>
          <p className="text-sm text-muted-foreground">
            {seesUsage
              ? `${seesAll ? "Everyone's" : "Your"} traffic through the gateway in the last 24 hours.`
              : "Use the sidebar to get around."}{" "}
            {me && <Badge variant="secondary">{roleLabel(me.role)}</Badge>}
          </p>
        </div>
        <Link href="/playground" className={buttonVariants({ variant: "outline" })}>
          <MessagesSquare data-icon="inline-start" />
          Open Playground
        </Link>
      </div>
      {seesUsage && <Overview seesKeys={seesKeys} />}
    </div>
  );
}

function Overview({ seesKeys }: { seesKeys: boolean }) {
  const day = useAnalytics(1);
  const week = useAnalytics(7);

  if (day.isPending || week.isPending) return <Skeleton className="h-80 w-full" />;
  if (day.isError || week.isError) {
    return <p className="text-muted-foreground">Couldn&apos;t load today&apos;s numbers.</p>;
  }
  const today = day.data.totals;
  const seven = week.data.totals;
  const topModels = [...day.data.by_model]
    .sort((a, b) => b.requests - a.requests)
    .slice(0, 5)
    .map((m) => ({ ...m, name: m.model }));

  return (
    <>
      <div className={`grid gap-4 sm:grid-cols-2 ${seesKeys ? "lg:grid-cols-4" : "lg:grid-cols-3"}`}>
        <Stat
          label="Spend"
          value={formatMoney(today.cost_usd)}
          sub={`${formatMoney(seven.cost_usd)} in the last 7 days`}
        />
        <Stat
          label="Requests"
          value={count(today.requests)}
          sub={`${count(seven.requests)} in the last 7 days`}
        />
        <Stat
          label="Error rate"
          value={today.requests ? `${((today.errors / today.requests) * 100).toFixed(1)}%` : "—"}
          sub={`${count(today.errors)} of ${count(today.requests)} requests failed`}
        />
        {seesKeys && <ActiveKeys />}
      </div>

      <div className="grid gap-4 lg:grid-cols-2">
        <SpendBars
          title="Top models, last 24 hours"
          note="By requests, with what they cost"
          rows={topModels}
          by="requests"
          empty="No requests in the last 24 hours. Try the Playground."
        />
        <AreaChart
          title="Requests per day, last 7 days"
          daily={week.data.daily}
          pick={(p) => p.requests}
        />
      </div>
    </>
  );
}

/** Keys that can call models now (not blocked or expired), and how many did today */
function ActiveKeys() {
  const { data: keys, isError, dataUpdatedAt: now } = useKeys();
  if (isError) return <Stat label="Active keys" value="—" sub="Couldn't load keys" />;
  if (!keys) return <Skeleton className="h-full min-h-24" />;
  const active = keys.filter(
    (k) => !k.blocked && (!k.expires_at || new Date(k.expires_at).getTime() > now),
  );
  const usedToday = active.filter(
    (k) => k.last_used_at && now - new Date(k.last_used_at).getTime() < DAY_MS,
  ).length;
  return (
    <Stat
      label="Active keys"
      value={count(active.length)}
      sub={`${count(usedToday)} used in the last 24 hours`}
    />
  );
}
