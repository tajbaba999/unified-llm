// Small shared formatters, so every table renders money, dates and lists the same way.

const usd = new Intl.NumberFormat(undefined, {
  style: "currency",
  currency: "USD",
  maximumFractionDigits: 4,
});

export function formatMoney(n: number | null | undefined): string {
  return n == null ? "—" : usd.format(n);
}

export function formatDateTime(iso: string | null | undefined, empty = "Never"): string {
  return iso
    ? new Date(iso).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" })
    : empty;
}

/** Date and time to the second, for log rows. */
export function formatTimestamp(iso: string): string {
  return new Date(iso).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "medium" });
}

/** "850 ms" or "1.4 s" */
export function formatLatency(ms: number): string {
  return ms >= 1000 ? `${(ms / 1000).toFixed(1)} s` : `${ms} ms`;
}

export function formatDate(iso: string | null | undefined, empty = "—"): string {
  return iso ? new Date(iso).toLocaleDateString(undefined, { dateStyle: "medium" }) : empty;
}

/** "a, b , c" → ["a","b","c"]. For the comma-separated model/fallback inputs. */
export function splitList(value: string): string[] {
  return value
    .split(",")
    .map((item) => item.trim())
    .filter(Boolean);
}

/** "openai/gpt-4o=5, b=10" → { "openai/gpt-4o": 5, b: 10 }. null if an entry isn't model=amount. */
export function parseModelBudgets(value: string): Record<string, number> | null {
  const out: Record<string, number> = {};
  for (const item of splitList(value)) {
    const at = item.lastIndexOf("=");
    const model = item.slice(0, at).trim();
    const amount = item.slice(at + 1).trim();
    const n = Number(amount);
    if (at < 0 || !model || !amount || !Number.isFinite(n) || n < 0) return null;
    out[model] = n;
  }
  return out;
}

export function formatModelBudgets(budgets: Record<string, number>): string {
  return Object.entries(budgets)
    .map(([model, max]) => `${model}=${max}`)
    .join(", ");
}

/** A blank field means "unset" (null); a non-number also becomes null. */
export function optionalNumber(value: string): number | null {
  const trimmed = value.trim();
  if (trimmed === "") return null;
  const n = Number(trimmed);
  return Number.isFinite(n) ? n : null;
}
