"use client";

import { useEffect, useState } from "react";
import { RefreshCw } from "lucide-react";
import { useKeys } from "@/api/queries/keys";
import { type LogEntry, type LogFilters, useLogs } from "@/api/queries/usage";
import { NoAccess } from "@/components/no-access";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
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
import { formatMoney } from "@/lib/format";
import { useCan } from "@/lib/permissions";

export default function LogsPage() {
  if (!useCan("usage:read:own")) return <NoAccess />;
  return <Logs />;
}

type Status = "all" | "success" | "error";
const statusItems: { value: Status; label: string }[] = [
  { value: "all", label: "Any status" },
  { value: "success", label: "Success" },
  { value: "error", label: "Errors" },
];
const textFilters = [
  { name: "model", label: "Model" },
  { name: "end_user", label: "End user" },
  { name: "tag", label: "Tag" },
] as const;
type Text = Record<(typeof textFilters)[number]["name"], string>;

function Logs() {
  const seesAll = useCan("usage:read:all");
  const { data: keys } = useKeys();
  const [status, setStatus] = useState<Status>("all");
  const [keyId, setKeyId] = useState(0);
  const [text, setText] = useState<Text>({ model: "", end_user: "", tag: "" });
  // Typing waits for a pause before querying
  const [typed, setTyped] = useState(text);
  useEffect(() => {
    const t = setTimeout(() => setTyped(text), 400);
    return () => clearTimeout(t);
  }, [text]);

  const filters: LogFilters = {
    status: status === "all" ? undefined : status,
    key_id: keyId || undefined,
    model: typed.model.trim() || undefined,
    end_user: typed.end_user.trim() || undefined,
    tag: typed.tag.trim() || undefined,
  };
  const filtered = Object.values(filters).some((v) => v !== undefined);
  const logs = useLogs(filters);
  const rows = logs.data?.pages.flatMap((p) => p.items) ?? [];
  const keyItems = [
    { value: 0, label: "Any key" },
    ...(keys ?? []).map((k) => ({ value: k.id, label: k.name })),
  ];

  return (
    <div className="space-y-6">
      <div className="flex items-start justify-between gap-4">
        <div>
          <h1 className="text-2xl font-semibold">Logs</h1>
          <p className="text-sm text-muted-foreground">
            {seesAll ? "Every request" : "Your requests"} through the gateway, newest first.
            Prompts and replies aren&apos;t stored.
          </p>
        </div>
        <Button variant="outline" onClick={() => logs.refetch()} disabled={logs.isFetching}>
          <RefreshCw className={logs.isFetching ? "animate-spin" : undefined} />
          Refresh
        </Button>
      </div>

      <div className="flex flex-wrap gap-2">
        <Select
          items={statusItems}
          value={status}
          onValueChange={(v) => setStatus((v as Status | null) ?? "all")}
        >
          <SelectTrigger className="w-36" aria-label="Status">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {statusItems.map((s) => (
              <SelectItem key={s.value} value={s.value}>
                {s.label}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
        {keyItems.length > 1 && (
          <Select
            items={keyItems}
            value={keyId}
            onValueChange={(v) => setKeyId((v as number | null) ?? 0)}
          >
            <SelectTrigger className="w-44" aria-label="Key">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {keyItems.map((k) => (
                <SelectItem key={k.value} value={k.value}>
                  {k.label}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        )}
        {textFilters.map((f) => (
          <Input
            key={f.name}
            className="w-44"
            placeholder={f.label}
            aria-label={f.label}
            value={text[f.name]}
            onChange={(e) => setText({ ...text, [f.name]: e.target.value })}
          />
        ))}
      </div>

      {logs.isPending ? (
        <Skeleton className="h-64 w-full" />
      ) : logs.isError ? (
        <p className="text-destructive">Couldn&apos;t load the logs: {logs.error.message}</p>
      ) : rows.length === 0 ? (
        <p className="py-10 text-center text-muted-foreground">
          {filtered ? "No requests match these filters." : "No requests yet."}
        </p>
      ) : (
        <>
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>Time</TableHead>
                <TableHead>Status</TableHead>
                <TableHead>Model</TableHead>
                <TableHead>Key</TableHead>
                <TableHead className="text-right">Tokens</TableHead>
                <TableHead className="text-right">Cost</TableHead>
                <TableHead className="text-right">Latency</TableHead>
                <TableHead>End user / tags</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {rows.map((e) => (
                <Row key={e.id} e={e} showUser={seesAll} />
              ))}
            </TableBody>
          </Table>
          {logs.hasNextPage && (
            <div className="flex justify-center">
              <Button
                variant="outline"
                onClick={() => logs.fetchNextPage()}
                disabled={logs.isFetchingNextPage}
              >
                {logs.isFetchingNextPage ? "Loading…" : "Load more"}
              </Button>
            </div>
          )}
        </>
      )}
    </div>
  );
}

function Row({ e, showUser }: { e: LogEntry; showUser: boolean }) {
  const key = e.key_name ?? (e.key_id ? `Deleted key #${e.key_id}` : "Master key");
  const owner = [showUser ? e.user_email : null, e.team_name].filter(Boolean).join(" · ");
  return (
    <TableRow>
      <TableCell className="whitespace-nowrap tabular-nums" title={`Request #${e.id}`}>
        {new Date(e.created_at).toLocaleString(undefined, {
          dateStyle: "medium",
          timeStyle: "medium",
        })}
      </TableCell>
      <TableCell>
        {e.status === "success" ? (
          <Badge variant="secondary">Success</Badge>
        ) : (
          <Badge variant="destructive">
            {e.status_code ? `Error ${e.status_code}` : e.status}
          </Badge>
        )}
      </TableCell>
      <TableCell>
        <div className="font-medium">{e.model}</div>
        <div className="text-xs text-muted-foreground">
          {e.provider}
          {e.streaming ? " · streamed" : ""}
        </div>
      </TableCell>
      <TableCell>
        <div className="font-medium">{key}</div>
        {owner && <div className="text-xs text-muted-foreground">{owner}</div>}
      </TableCell>
      <TableCell
        className="text-right tabular-nums"
        title={`${e.prompt_tokens.toLocaleString()} in, ${e.completion_tokens.toLocaleString()} out`}
      >
        {(e.prompt_tokens + e.completion_tokens).toLocaleString()}
      </TableCell>
      <TableCell className="text-right tabular-nums">{formatMoney(e.cost_usd)}</TableCell>
      <TableCell className="text-right tabular-nums">
        {e.latency_ms >= 1000 ? `${(e.latency_ms / 1000).toFixed(1)} s` : `${e.latency_ms} ms`}
      </TableCell>
      <TableCell>
        {e.end_user && <div className="text-sm">{e.end_user}</div>}
        {e.tags.length > 0 && (
          <div className="mt-1 flex flex-wrap gap-1">
            {e.tags.map((t) => (
              <Badge key={t} variant="outline">
                {t}
              </Badge>
            ))}
          </div>
        )}
        {!e.end_user && e.tags.length === 0 && <span className="text-muted-foreground">—</span>}
      </TableCell>
    </TableRow>
  );
}
