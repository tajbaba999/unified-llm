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

/** A blank field means "unset" (null); a non-number also becomes null. */
export function optionalNumber(value: string): number | null {
  const trimmed = value.trim();
  if (trimmed === "") return null;
  const n = Number(trimmed);
  return Number.isFinite(n) ? n : null;
}
