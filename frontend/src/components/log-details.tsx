"use client";

import type { ReactNode } from "react";
import { useLogDetail, type LogEntry } from "@/api/queries/usage";
import { Badge } from "@/components/ui/badge";
import {
  Sheet,
  SheetContent,
  SheetDescription,
  SheetHeader,
  SheetTitle,
} from "@/components/ui/sheet";
import { Skeleton } from "@/components/ui/skeleton";
import { formatLatency, formatMoney, formatTimestamp } from "@/lib/format";
import { conversation, maskedParts, replyText } from "@/lib/messages";

/** How a log row names the key: Playground chats as a user have none */
export function keyLabel(e: LogEntry): string {
  if (e.key_name) return e.key_name;
  if (e.key_id) return `Deleted key #${e.key_id}`;
  return e.user_id ? "No key (Playground)" : "Master key";
}

export function StatusBadge({ e }: { e: LogEntry }) {
  return e.status === "success" ? (
    <Badge variant="secondary">Success</Badge>
  ) : (
    <Badge variant="destructive">{e.status_code ? `Error ${e.status_code}` : e.status}</Badge>
  );
}

/** Text with what guardrails masked (e.g. "[EMAIL]") highlighted */
function Masked({ text }: { text: string }) {
  return maskedParts(text).map((p, i) =>
    p.masked ? (
      <mark
        key={i}
        title="Masked by a guardrail"
        className="rounded bg-amber-200 px-0.5 text-foreground dark:bg-amber-500/40"
      >
        {p.text}
      </mark>
    ) : (
      p.text
    ),
  );
}

const json = (v: unknown) => JSON.stringify(v, null, 2);

function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="space-y-2">
      <h3 className="font-medium">{title}</h3>
      {children}
    </section>
  );
}

/** A request's prompt, reply and particulars, in a side panel */
export function LogDetails({ entry, onClose }: { entry: LogEntry | null; onClose: () => void }) {
  const detail = useLogDetail(entry?.id ?? null);
  const d = detail.data;
  const lines = d ? conversation(d.request) : null;
  const reply = d ? replyText(d.response) : null;
  const notKept =
    d?.api === "guardrails"
      ? "A guardrail blocked this request, so what it said wasn't kept."
      : "Not kept: prompts and replies are off (LOG_MESSAGES=false), or this request is from before they were kept.";

  return (
    <Sheet open={!!entry} onOpenChange={(open) => !open && onClose()}>
      <SheetContent className="w-full overflow-y-auto sm:max-w-2xl">
        {entry && (
          <>
            <SheetHeader>
              <SheetTitle className="flex items-center gap-2">
                {entry.model} <StatusBadge e={entry} />
              </SheetTitle>
              <SheetDescription>
                Request #{entry.id} · {formatTimestamp(entry.created_at)}
              </SheetDescription>
            </SheetHeader>

            <div className="space-y-6 px-4 pb-6">
              <dl className="grid grid-cols-[auto_1fr] gap-x-6 gap-y-1.5">
                {(
                  [
                    ["Provider", `${entry.provider}${entry.streaming ? " · streamed" : ""}`],
                    ["API", d?.api],
                    ["Key", keyLabel(entry)],
                    ["User", [entry.user_email, entry.team_name].filter(Boolean).join(" · ")],
                    [
                      "Tokens",
                      `${entry.prompt_tokens.toLocaleString()} in · ${entry.completion_tokens.toLocaleString()} out`,
                    ],
                    ["Cost", formatMoney(entry.cost_usd)],
                    ["Latency", formatLatency(entry.latency_ms)],
                    ["End user", entry.end_user],
                    ["Tags", entry.tags.join(", ")],
                  ] as const
                )
                  .filter(([, value]) => value)
                  .map(([label, value]) => (
                    <div key={label} className="contents">
                      <dt className="text-muted-foreground">{label}</dt>
                      <dd className="font-mono text-xs leading-5 break-all">{value}</dd>
                    </div>
                  ))}
              </dl>

              {d?.error && (
                <p className="rounded-lg bg-destructive/10 px-3 py-2 text-destructive">{d.error}</p>
              )}

              {detail.isPending ? (
                <Skeleton className="h-40 w-full" />
              ) : detail.isError ? (
                <p className="text-destructive">
                  Couldn&apos;t load the details: {detail.error.message}
                </p>
              ) : (
                <>
                  <Section title="Request">
                    {d?.request == null ? (
                      <p className="text-muted-foreground">{notKept}</p>
                    ) : lines ? (
                      <div className="space-y-2">
                        {lines.map((l, i) => (
                          <div key={i} className="rounded-lg border px-3 py-2">
                            <div className="text-xs text-muted-foreground uppercase">{l.role}</div>
                            <div className="break-words whitespace-pre-wrap">
                              <Masked text={l.text} />
                            </div>
                          </div>
                        ))}
                      </div>
                    ) : (
                      <pre className="overflow-x-auto rounded-lg bg-muted p-3 text-xs">
                        {json(d.request)}
                      </pre>
                    )}
                  </Section>

                  {entry.status === "success" && (
                    <Section title="Reply">
                      {d?.response == null ? (
                        <p className="text-muted-foreground">{notKept}</p>
                      ) : reply != null ? (
                        <div className="rounded-lg bg-muted px-3 py-2 break-words whitespace-pre-wrap">
                          <Masked text={reply} />
                        </div>
                      ) : (
                        <pre className="overflow-x-auto rounded-lg bg-muted p-3 text-xs">
                          {json(d.response)}
                        </pre>
                      )}
                    </Section>
                  )}

                  {(d?.request != null || d?.response != null) && (
                    <details>
                      <summary className="cursor-pointer text-muted-foreground">Raw JSON</summary>
                      <pre className="mt-2 overflow-x-auto rounded-lg bg-muted p-3 text-xs">
                        {json({ request: d?.request, response: d?.response })}
                      </pre>
                    </details>
                  )}
                </>
              )}
            </div>
          </>
        )}
      </SheetContent>
    </Sheet>
  );
}
