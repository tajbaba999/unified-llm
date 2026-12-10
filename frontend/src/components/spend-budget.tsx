import { cn } from "@/lib/utils";
import { formatDate, formatMoney } from "@/lib/format";

/** Spend, a bar against the budget when one is set, and when spend next resets. */
export function SpendBudget({
  spend,
  max,
  resetAt,
}: {
  spend: number;
  max?: number | null;
  resetAt?: string | null;
}) {
  const pct = max != null && max > 0 ? Math.min(100, (spend / max) * 100) : null;
  return (
    <div className="min-w-28 space-y-1">
      <div className="text-sm tabular-nums">
        {formatMoney(spend)}
        {max != null && <span className="text-muted-foreground"> / {formatMoney(max)}</span>}
      </div>
      {pct != null && (
        <div
          className="h-1.5 w-full overflow-hidden rounded-full bg-muted"
          role="progressbar"
          aria-valuenow={Math.round(pct)}
          aria-valuemin={0}
          aria-valuemax={100}
        >
          <div
            className={cn(
              "h-full rounded-full transition-all",
              pct >= 100 ? "bg-destructive" : pct >= 80 ? "bg-amber-500" : "bg-primary",
            )}
            style={{ width: `${pct}%` }}
          />
        </div>
      )}
      {resetAt && (
        <div className="text-xs text-muted-foreground">Resets {formatDate(resetAt)}</div>
      )}
    </div>
  );
}
