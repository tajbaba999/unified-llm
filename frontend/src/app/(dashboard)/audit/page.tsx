"use client";

import { Fragment, useState } from "react";
import { RefreshCw } from "lucide-react";
import { type AuditEntry, useAuditLog } from "@/api/queries/audit";
import { NoAccess } from "@/components/no-access";
import { Button } from "@/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Skeleton } from "@/components/ui/skeleton";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import { formatTimestamp } from "@/lib/format";
import { useCan } from "@/lib/permissions";

export default function AuditPage() {
  if (!useCan("audit:read")) return <NoAccess />;
  return <Audit />;
}

const kinds = [
  { value: "all", label: "Everything" },
  { value: "key", label: "Keys" },
  { value: "team", label: "Teams" },
  { value: "user", label: "Users" },
  { value: "model", label: "Models" },
  { value: "deployment", label: "Deployments" },
  { value: "provider", label: "Providers" },
  { value: "auth", label: "Sign-ins" },
];

const actors: Record<string, string> = {
  master_key: "Master key",
  anonymous: "Not signed in",
};

const signIns: Record<string, string> = {
  "auth.login": "Signed in",
  "auth.login_failed": "Failed sign-in",
  "auth.password_change": "Changed password",
};

const verbs: Record<string, string> = {
  create: "Created",
  update: "Updated",
  delete: "Deleted",
  block: "Blocked",
  unblock: "Unblocked",
  regenerate: "Regenerated",
  member_add: "Added a member to",
  member_remove: "Removed a member from",
};

/** "team.member_add" → "Added a member to team" */
function describe(action: string) {
  if (signIns[action]) return signIns[action];
  const [kind, verb] = action.split(".");
  return verbs[verb] ? `${verbs[verb]} ${kind}` : action;
}

function Audit() {
  const [kind, setKind] = useState("all");
  const log = useAuditLog(kind === "all" ? undefined : kind);
  const rows = log.data?.pages.flatMap((p) => p.items) ?? [];

  return (
    <div className="space-y-6">
      <div className="flex items-start justify-between gap-4">
        <div>
          <h1 className="text-2xl font-semibold">Audit log</h1>
          <p className="text-sm text-muted-foreground">
            Every change to keys, teams, users, models and providers, and every sign-in.
          </p>
        </div>
        <Button variant="outline" onClick={() => log.refetch()} disabled={log.isFetching}>
          <RefreshCw className={log.isFetching ? "animate-spin" : undefined} />
          Refresh
        </Button>
      </div>

      <Select items={kinds} value={kind} onValueChange={(v) => setKind((v as string) ?? "all")}>
        <SelectTrigger className="w-44" aria-label="Show changes to">
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          {kinds.map((k) => (
            <SelectItem key={k.value} value={k.value}>
              {k.label}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>

      {log.isPending ? (
        <Skeleton className="h-64 w-full" />
      ) : log.isError ? (
        <p className="text-destructive">Couldn&apos;t load the audit log: {log.error.message}</p>
      ) : rows.length === 0 ? (
        <p className="py-10 text-center text-muted-foreground">No changes recorded yet.</p>
      ) : (
        <>
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>Time</TableHead>
                <TableHead>Who</TableHead>
                <TableHead>Change</TableHead>
                <TableHead>Details</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {rows.map((e) => (
                <Row key={e.id} e={e} />
              ))}
            </TableBody>
          </Table>
          {log.hasNextPage && (
            <div className="flex justify-center">
              <Button
                variant="outline"
                onClick={() => log.fetchNextPage()}
                disabled={log.isFetchingNextPage}
              >
                {log.isFetchingNextPage ? "Loading…" : "Load more"}
              </Button>
            </div>
          )}
        </>
      )}
    </div>
  );
}

function Row({ e }: { e: AuditEntry }) {
  const who = e.actor_email ?? actors[e.actor] ?? e.actor;
  // Fields the request didn't send are recorded as null
  const details = Object.entries(e.details as Record<string, unknown>).filter(([, v]) => v != null);
  return (
    <TableRow className="align-top">
      <TableCell className="whitespace-nowrap tabular-nums">{formatTimestamp(e.created_at)}</TableCell>
      <TableCell>{who}</TableCell>
      <TableCell>
        <div>{describe(e.action)}</div>
        <div className="font-medium">{e.target_name ?? e.target}</div>
        <div className="text-xs text-muted-foreground">
          {e.target_name ? e.target : "No longer exists"}
        </div>
      </TableCell>
      <TableCell>
        {details.length === 0 ? (
          <span className="text-muted-foreground">—</span>
        ) : (
          <dl className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-0.5 text-xs">
            {details.map(([k, v]) => (
              <Fragment key={k}>
                <dt className="text-muted-foreground">{k}</dt>
                <dd className="break-all">{typeof v === "string" ? v : JSON.stringify(v)}</dd>
              </Fragment>
            ))}
          </dl>
        )}
      </TableCell>
    </TableRow>
  );
}
