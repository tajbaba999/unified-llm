"use client";

import { useEffect, useRef, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Send, Square, Trash2 } from "lucide-react";
import { playgroundModels, sendChat, type Message, type Reply } from "@/api/playground";
import { GuardrailPicker } from "@/components/guardrail-picker";
import { Button } from "@/components/ui/button";
import { Field, FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { useCan } from "@/lib/permissions";

type Turn = { prompt: string; model: string; text: string; reply?: Reply; error?: string };
type As = "me" | "key";

const asItems: { value: As; label: string }[] = [
  { value: "me", label: "You" },
  { value: "key", label: "A virtual key" },
];

// Playground costs are often fractions of a cent
const usd = new Intl.NumberFormat(undefined, {
  style: "currency",
  currency: "USD",
  maximumSignificantDigits: 2,
});
const seconds = (ms: number) => (ms < 1000 ? `${Math.round(ms)} ms` : `${(ms / 1000).toFixed(1)} s`);

const textareaClass =
  "w-full min-w-0 resize-none rounded-lg border border-input bg-transparent px-2.5 py-2 text-sm transition-colors outline-none placeholder:text-muted-foreground focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 dark:bg-input/30";

export default function PlaygroundPage() {
  const canUse = useCan("models:use");
  const [as, setAs] = useState<As>(canUse ? "me" : "key");
  const [draftKey, setDraftKey] = useState("");
  const [key, setKey] = useState("");
  const [model, setModel] = useState("");
  const [stream, setStream] = useState(true);
  const [guardrails, setGuardrails] = useState<string[]>([]);
  const [turns, setTurns] = useState<Turn[]>([]);
  const [prompt, setPrompt] = useState("");
  const [busy, setBusy] = useState<AbortController | null>(null);
  const end = useRef<HTMLDivElement>(null);

  const usedKey = as === "key" ? key : "";
  const models = useQuery({
    queryKey: ["playground-models", usedKey],
    queryFn: ({ signal }) => playgroundModels(usedKey, signal),
    enabled: as === "me" || !!key,
    retry: false,
  });
  const chosen = models.data?.includes(model) ? model : (models.data?.[0] ?? "");

  useEffect(() => end.current?.scrollIntoView({ block: "end" }), [turns]);

  const update = (i: number, change: Partial<Turn>) =>
    setTurns((all) => all.map((t, j) => (j === i ? { ...t, ...change } : t)));

  async function send(e?: { preventDefault(): void }) {
    e?.preventDefault();
    const text = prompt.trim();
    if (!text || !chosen || busy) return;
    // Turns that failed (say, blocked by a guardrail) aren't sent again
    const history: Message[] = turns
      .filter((t) => !t.error)
      .flatMap((t) => [
        { role: "user" as const, content: t.prompt },
        { role: "assistant" as const, content: t.text },
      ]);
    const i = turns.length;
    const abort = new AbortController();
    setTurns([...turns, { prompt: text, model: chosen, text: "" }]);
    setPrompt("");
    setBusy(abort);
    try {
      const reply = await sendChat({
        model: chosen,
        messages: [...history, { role: "user", content: text }],
        key: usedKey,
        stream,
        guardrails,
        signal: abort.signal,
        onText: (text) => update(i, { text }),
      });
      update(i, { reply, text: reply.text });
    } catch (err) {
      update(i, { error: abort.signal.aborted ? "Stopped." : (err as Error).message });
    } finally {
      setBusy(null);
    }
  }

  return (
    <div className="flex h-[calc(100svh-6.5rem)] flex-col gap-4">
      <div className="flex items-start justify-between gap-4">
        <div>
          <h1 className="text-2xl font-semibold">Playground</h1>
          <p className="text-sm text-muted-foreground">
            Chat with any model through the gateway, and see which provider answered, how fast,
            what it cost and which guardrails ran.
          </p>
        </div>
        <Button variant="outline" onClick={() => setTurns([])} disabled={!turns.length || !!busy}>
          <Trash2 data-icon="inline-start" />
          Clear
        </Button>
      </div>

      <div className="flex flex-wrap items-end gap-3">
        <Field className="w-auto min-w-40">
          <FieldLabel htmlFor="pg-as">Chat as</FieldLabel>
          <Select
            items={canUse ? asItems : asItems.slice(1)}
            value={as}
            onValueChange={(v) => v && setAs(v as As)}
          >
            <SelectTrigger id="pg-as">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {(canUse ? asItems : asItems.slice(1)).map((a) => (
                <SelectItem key={a.value} value={a.value}>
                  {a.label}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </Field>
        {as === "key" && (
          <Field className="w-auto min-w-64">
            <FieldLabel htmlFor="pg-key">Virtual key</FieldLabel>
            <Input
              id="pg-key"
              type="password"
              autoComplete="off"
              placeholder="sk-… (press Enter)"
              value={draftKey}
              onChange={(e) => setDraftKey(e.target.value)}
              onBlur={() => setKey(draftKey.trim())}
              onKeyDown={(e) => e.key === "Enter" && setKey(draftKey.trim())}
            />
          </Field>
        )}
        <Field className="w-auto min-w-56">
          <FieldLabel htmlFor="pg-model">Model</FieldLabel>
          <Select
            items={(models.data ?? []).map((m) => ({ value: m, label: m }))}
            value={chosen}
            onValueChange={(m) => m && setModel(m)}
          >
            <SelectTrigger id="pg-model" disabled={!models.data?.length}>
              <SelectValue placeholder={models.isFetching ? "Loading…" : "No models"} />
            </SelectTrigger>
            <SelectContent>
              {(models.data ?? []).map((m) => (
                <SelectItem key={m} value={m}>
                  {m}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </Field>
        <label className="flex h-8 items-center gap-2 text-sm">
          <input type="checkbox" checked={stream} onChange={(e) => setStream(e.target.checked)} />
          Stream
        </label>
      </div>
      {models.isError && <p className="text-sm text-destructive">{models.error.message}</p>}
      <GuardrailPicker
        value={guardrails}
        onChange={setGuardrails}
        note={
          as === "key"
            ? "The key's and its team's guardrails run too. Tick others to try them on this chat."
            : "Tick guardrails to try them on this chat."
        }
      />

      <div className="flex-1 space-y-4 overflow-y-auto rounded-lg border p-4">
        {turns.length === 0 && (
          <p className="text-sm text-muted-foreground">
            Send a message to start. Try one with an email address in it to see a guardrail at
            work.
          </p>
        )}
        {turns.map((t, i) => (
          <div key={i} className="space-y-2">
            <div className="ml-auto w-fit max-w-[80%] rounded-lg bg-primary px-3 py-2 text-sm whitespace-pre-wrap text-primary-foreground">
              {t.prompt}
            </div>
            {(t.text || !t.error) && (
              <div className="w-fit max-w-[80%] rounded-lg bg-muted px-3 py-2 text-sm whitespace-pre-wrap">
                {t.text || <span className="text-muted-foreground">…</span>}
              </div>
            )}
            {t.error && <p className="text-sm text-destructive">{t.error}</p>}
            {t.reply && <ReplyInfo asked={t.model} reply={t.reply} />}
          </div>
        ))}
        <div ref={end} />
      </div>

      <form onSubmit={send} className="flex items-end gap-2">
        <textarea
          aria-label="Message"
          rows={2}
          className={textareaClass}
          placeholder="Message (Enter to send, Shift+Enter for a new line)"
          value={prompt}
          onChange={(e) => setPrompt(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) send(e);
          }}
        />
        {busy ? (
          <Button type="button" variant="outline" onClick={() => busy.abort()}>
            <Square data-icon="inline-start" />
            Stop
          </Button>
        ) : (
          <Button type="submit" disabled={!prompt.trim() || !chosen}>
            <Send data-icon="inline-start" />
            Send
          </Button>
        )}
      </form>
    </div>
  );
}

/** Who answered, how fast, what it cost, which guardrails ran */
function ReplyInfo({ asked, reply }: { asked: string; reply: Reply }) {
  const { usage, firstTokenMs, totalMs } = reply;
  const out = usage?.completion_tokens ?? 0;
  const generating = firstTokenMs != null ? (totalMs - firstTokenMs) / 1000 : 0;
  const answeredBy = reply.model ?? asked;
  const parts = [
    `${answeredBy}${reply.provider ? ` via ${reply.provider}` : ""}`,
    answeredBy !== asked && `fallback from ${asked}`,
    reply.cached && "cache hit",
    firstTokenMs != null && `first token ${seconds(firstTokenMs)}`,
    `total ${seconds(totalMs)}`,
    out > 0 && generating > 0 && `${Math.round(out / generating)} tokens/s`,
    usage && `${usage.prompt_tokens ?? 0} in · ${out} out`,
    reply.cached ? usd.format(0) : usage?.cost != null && usd.format(usage.cost),
    reply.guardrails && `guardrails: ${reply.guardrails}`,
  ].filter(Boolean);
  return <p className="text-xs text-muted-foreground">{parts.join(" · ")}</p>;
}
