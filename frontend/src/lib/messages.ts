// Reading the prompts and replies kept in the request log, whatever API they came through

export type Line = { role: string; text: string };

type Obj = Record<string, unknown>;
const isObj = (v: unknown): v is Obj => typeof v === "object" && v !== null && !Array.isArray(v);

/** A message's text: a string, or parts (OpenAI, Anthropic) with images and the like named */
export function textOf(content: unknown): string {
  if (typeof content === "string") return content;
  if (!Array.isArray(content)) return "";
  return content
    .map((part) => {
      if (typeof part === "string") return part;
      if (isObj(part) && typeof part.text === "string") return part.text;
      const kind = isObj(part) ? String(part.type ?? "attachment") : "attachment";
      return `[${kind.replace(/^input_/, "").replace(/_url$/, "")}]`;
    })
    .join("\n");
}

function line(m: Obj): Line {
  const text = textOf(m.content);
  const calls = Array.isArray(m.tool_calls)
    ? m.tool_calls.map((c) => (isObj(c) && isObj(c.function) ? c.function.name : "?")).join(", ")
    : "";
  return { role: String(m.role ?? "user"), text: text || (calls ? `[calls ${calls}]` : "") };
}

/** The conversation a request sent, or null when it isn't one (rerank, say) */
export function conversation(request: unknown): Line[] | null {
  if (!isObj(request)) return null;
  const { messages, input, prompt } = request;
  const asked = Array.isArray(messages)
    ? messages
    : typeof input === "string" || typeof prompt === "string"
      ? [{ content: input ?? prompt }]
      : Array.isArray(input)
        ? input.map((i) => (typeof i === "string" ? { content: i } : i))
        : null;
  if (!asked) return null;
  const system = request.system ?? request.instructions;
  return [
    ...(system ? [{ role: "system", text: textOf(system) }] : []),
    ...asked.filter(isObj).map(line),
  ];
}

/** A reply's text: a chat message, a whole chat or Anthropic reply, or a Responses API reply */
export function replyText(response: unknown): string | null {
  if (typeof response === "string") return response;
  if (!isObj(response)) return null;
  const choice = Array.isArray(response.choices) ? response.choices[0] : undefined;
  const message = isObj(choice) && isObj(choice.message) ? choice.message : response;
  const text = line(message).text;
  if (text) return text;
  if (typeof response.output_text === "string") return response.output_text;
  if (Array.isArray(response.output)) {
    return response.output.map((o) => (isObj(o) ? textOf(o.content) : "")).join("\n") || null;
  }
  return null;
}

const MASK = /(\[(?:EMAIL|PHONE|CREDIT_CARD|SSN|IP_ADDRESS|SECRET|REDACTED)\])/;

/** Text split around what guardrails masked, e.g. "[EMAIL]", to highlight it */
export function maskedParts(text: string): { text: string; masked: boolean }[] {
  return text
    .split(MASK)
    .filter(Boolean)
    .map((t) => ({ text: t, masked: MASK.test(t) }));
}
