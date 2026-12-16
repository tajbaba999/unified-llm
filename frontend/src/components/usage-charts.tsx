"use client";

import { useState } from "react";
import { type DailyPoint, useAnalytics } from "@/api/queries/usage";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Skeleton } from "@/components/ui/skeleton";
import { formatMoney } from "@/lib/format";

const RANGES = [7, 30, 90] as const;
const count = (n: number) => n.toLocaleString();
const shortDay = (iso: string) =>
  new Date(iso).toLocaleDateString(undefined, { month: "short", day: "numeric" });

/** Request and spend analytics. Server scopes the data by permission (all users vs. own). */
export function UsageAnalytics() {
  const [days, setDays] = useState<number>(7);
  const { data, isPending, isError } = useAnalytics(days);

  return (
    <section className="space-y-4">
      <div className="flex items-center justify-between">
        <h2 className="text-lg font-semibold">Activity</h2>
        <div className="flex gap-1 rounded-md border p-0.5">
          {RANGES.map((d) => (
            <button
              key={d}
              type="button"
              onClick={() => setDays(d)}
              className={`rounded px-2.5 py-1 text-xs font-medium ${
                days === d ? "bg-primary text-primary-foreground" : "text-muted-foreground"
              }`}
            >
              {d}d
            </button>
          ))}
        </div>
      </div>

      {isPending ? (
        <Skeleton className="h-72 w-full" />
      ) : isError || !data ? (
        <p className="text-muted-foreground">Couldn&apos;t load analytics.</p>
      ) : (
        <>
          <div className="grid gap-4 sm:grid-cols-2 lg:grid-cols-4">
            <Stat label="Requests" value={count(data.totals.requests)} />
            <Stat
              label="Errors"
              value={count(data.totals.errors)}
              sub={errorRate(data.totals.requests, data.totals.errors)}
            />
            <Stat
              label="Tokens"
              value={count(data.totals.prompt_tokens + data.totals.completion_tokens)}
            />
            <Stat label="Spend" value={formatMoney(data.totals.cost_usd)} />
            <Stat
              label="Cache hits"
              value={hitRate(data.totals.requests, data.totals.cache_hits)}
              sub={cacheSub(data.totals.cache_hits, data.totals.cache_savings)}
            />
          </div>

          <div className="grid gap-4 lg:grid-cols-2">
            <AreaChart title="Requests per day" daily={data.daily} pick={(p) => p.requests} />
            <AreaChart
              title="Spend per day"
              daily={data.daily}
              pick={(p) => p.cost_usd}
              format={formatMoney}
            />
          </div>

          <SpendBars
            title="Spend by model"
            rows={data.by_model.map((r) => ({ ...r, name: r.model }))}
            empty="No requests yet."
          />
          <div className="grid gap-4 lg:grid-cols-2">
            <SpendBars
              title="Spend by end user"
              rows={data.by_end_user}
              empty="No requests with a user field yet."
            />
            <SpendBars
              title="Spend by tag"
              note="A request with several tags counts under each."
              rows={data.by_tag}
              empty="No tagged requests yet. Tag requests with metadata.tags."
            />
          </div>
        </>
      )}
    </section>
  );
}

function errorRate(requests: number, errors: number) {
  if (requests === 0) return "—";
  return `${((errors / requests) * 100).toFixed(1)}% of requests`;
}

function hitRate(requests: number, hits: number) {
  if (requests === 0) return "0%";
  return `${((hits / requests) * 100).toFixed(1)}%`;
}

function cacheSub(hits: number, savings: number) {
  const label = `${count(hits)} ${hits === 1 ? "hit" : "hits"}`;
  return savings > 0 ? `${label} · ~${formatMoney(savings)} saved` : label;
}

function Stat({ label, value, sub }: { label: string; value: string; sub?: string }) {
  return (
    <Card>
      <CardHeader>
        <CardDescription>{label}</CardDescription>
        <CardTitle className="text-2xl tabular-nums">{value}</CardTitle>
        {sub ? <p className="text-xs text-muted-foreground">{sub}</p> : null}
      </CardHeader>
    </Card>
  );
}

const W = 560;
const H = 180;
const PAD = 8;

/** Single-series area chart. Monochrome by design: one hue, encoded by height, so no legend
 *  and no colorblind concern. Native <title> gives per-point hover. */
function AreaChart({
  title,
  daily,
  pick,
  format = count,
}: {
  title: string;
  daily: DailyPoint[];
  pick: (p: DailyPoint) => number;
  format?: (n: number) => string;
}) {
  const values = daily.map(pick);
  const max = Math.max(...values) || 1;
  const latest = values.at(-1) ?? 0;

  // x evenly spaced; y from the baseline up. One point still draws a dot.
  const x = (i: number) =>
    PAD + (daily.length <= 1 ? (W - 2 * PAD) / 2 : (i * (W - 2 * PAD)) / (daily.length - 1));
  const y = (v: number) => H - PAD - (v / max) * (H - 2 * PAD);
  const pts = values.map((v, i) => [x(i), y(v)] as const);
  const line = pts.map(([px, py]) => `${px},${py}`).join(" ");
  const area = `${PAD},${H - PAD} ${line} ${x(values.length - 1)},${H - PAD}`;

  return (
    <Card>
      <CardHeader className="pb-2">
        <CardDescription>{title}</CardDescription>
        <CardTitle className="text-xl tabular-nums">{format(latest)}</CardTitle>
      </CardHeader>
      <CardContent>
        {daily.length === 0 ? (
          <p className="py-10 text-center text-sm text-muted-foreground">No requests yet.</p>
        ) : (
          <>
            <svg
              viewBox={`0 0 ${W} ${H}`}
              className="h-40 w-full text-primary"
              preserveAspectRatio="none"
              role="img"
              aria-label={title}
            >
              <line
                x1={PAD}
                y1={H - PAD}
                x2={W - PAD}
                y2={H - PAD}
                className="stroke-border"
                strokeWidth={1}
                vectorEffect="non-scaling-stroke"
              />
              <polygon points={area} className="fill-primary/10" />
              <polyline
                points={line}
                fill="none"
                className="stroke-primary"
                strokeWidth={2}
                strokeLinejoin="round"
                vectorEffect="non-scaling-stroke"
              />
              {pts.map(([px, py], i) => (
                <circle key={i} cx={px} cy={py} r={8} fill="transparent">
                  <title>{`${shortDay(daily[i].day)}: ${format(pick(daily[i]))}`}</title>
                </circle>
              ))}
            </svg>
            <div className="mt-1 flex justify-between text-xs text-muted-foreground">
              <span>{shortDay(daily[0].day)}</span>
              <span>{shortDay(daily.at(-1)!.day)}</span>
            </div>
          </>
        )}
      </CardContent>
    </Card>
  );
}

/** Top entries by spend, as a horizontal bar list (magnitude by identity). */
function SpendBars({
  title,
  note,
  rows,
  empty,
}: {
  title: string;
  note?: string;
  rows: { name: string; requests: number; cost_usd: number }[];
  empty: string;
}) {
  // Not Math.max(1, …): spend under $1 would leave every bar a sliver
  const max = Math.max(...rows.map((r) => r.cost_usd)) || 1;
  return (
    <Card>
      <CardHeader className="pb-2">
        <CardDescription>{title}</CardDescription>
        {note ? <p className="text-xs text-muted-foreground">{note}</p> : null}
      </CardHeader>
      <CardContent>
        {rows.length === 0 ? (
          <p className="py-6 text-center text-sm text-muted-foreground">{empty}</p>
        ) : (
          <ul className="space-y-2.5">
            {rows.map((r) => (
              <li key={r.name} className="space-y-1" title={`${count(r.requests)} requests`}>
                <div className="flex items-baseline justify-between gap-3 text-sm">
                  <span className="truncate font-medium">{r.name}</span>
                  <span className="tabular-nums text-muted-foreground">
                    {formatMoney(r.cost_usd)}
                  </span>
                </div>
                <div className="h-2 w-full rounded bg-muted">
                  <div
                    className="h-2 rounded bg-primary"
                    style={{ width: `${(r.cost_usd / max) * 100}%` }}
                  />
                </div>
              </li>
            ))}
          </ul>
        )}
      </CardContent>
    </Card>
  );
}
