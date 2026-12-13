// The Playground's calls. Plain fetch, not openapi-fetch: replies stream.

export type Usage = { prompt_tokens?: number; completion_tokens?: number; cost?: number };

/** A finished reply and what the gateway said about it */
export type Reply = {
  text: string;
  /** What answered: differs from the model asked for after a fallback */
  model?: string;
  provider?: string;
  /** Guardrails that ran, comma-separated */
  guardrails?: string;
  cached: boolean;
  usage?: Usage;
  firstTokenMs?: number;
  totalMs: number;
};

export type Message = { role: "user" | "assistant"; content: string };

/** A pasted virtual key; none = the signed-in user */
const keyHeader = (key: string): Record<string, string> => (key ? { "x-api-key": key } : {});

/** The gateway's `{error: {message}}`, or the admin API's plain text */
async function failure(r: Response): Promise<Error> {
  const text = await r.text();
  try {
    return new Error(JSON.parse(text).error?.message ?? text);
  } catch {
    return new Error(text || r.statusText);
  }
}

export async function playgroundModels(key: string, signal?: AbortSignal): Promise<string[]> {
  const r = await fetch("/api/v1/playground/models", { headers: keyHeader(key), signal });
  if (!r.ok) throw await failure(r);
  const list: { data: { id: string }[] } = await r.json();
  return list.data.map((m) => m.id);
}

/** The `data:` payloads of a server-sent event stream */
export async function* sseData(body: ReadableStream<Uint8Array>): AsyncGenerator<string> {
  const reader = body.getReader();
  const decoder = new TextDecoder();
  let buffer = "";
  for (;;) {
    const { value, done } = await reader.read();
    if (done) return;
    buffer += decoder.decode(value, { stream: true });
    let end;
    while ((end = buffer.indexOf("\n\n")) >= 0) {
      const event = buffer.slice(0, end);
      buffer = buffer.slice(end + 2);
      for (const line of event.split("\n")) {
        if (line.startsWith("data:")) yield line.slice(5).trim();
      }
    }
  }
}

/** Sends a chat; `onText` gets the reply so far as it streams in */
export async function sendChat({
  model,
  messages,
  key,
  stream,
  guardrails,
  signal,
  onText,
}: {
  model: string;
  messages: Message[];
  key: string;
  stream: boolean;
  guardrails: string[];
  signal: AbortSignal;
  onText: (text: string) => void;
}): Promise<Reply> {
  const started = performance.now();
  const r = await fetch("/api/v1/playground/chat/completions", {
    method: "POST",
    headers: { "content-type": "application/json", ...keyHeader(key) },
    body: JSON.stringify({
      model,
      messages,
      stream,
      ...(stream && { stream_options: { include_usage: true } }),
      ...(guardrails.length > 0 && { guardrails }),
      metadata: { tags: ["playground"] },
    }),
    signal,
  });
  if (!r.ok) throw await failure(r);
  const header = (name: string) => r.headers.get(name) ?? undefined;
  const reply: Reply = {
    text: "",
    model: header("x-ullm-model"),
    provider: header("x-ullm-provider"),
    guardrails: header("x-ullm-guardrails"),
    cached: header("x-ullm-cache") === "hit",
    totalMs: 0,
  };
  if (stream && r.body) {
    for await (const data of sseData(r.body)) {
      if (data === "[DONE]") break;
      const chunk = JSON.parse(data);
      const delta = chunk.choices?.[0]?.delta?.content;
      if (delta) {
        reply.firstTokenMs ??= performance.now() - started;
        reply.text += delta;
        onText(reply.text);
      }
      if (chunk.usage) reply.usage = chunk.usage;
    }
  } else {
    const body = await r.json();
    reply.text = body.choices?.[0]?.message?.content ?? "";
    reply.usage = body.usage;
    reply.model ??= body.model;
    onText(reply.text);
  }
  reply.totalMs = performance.now() - started;
  return reply;
}
