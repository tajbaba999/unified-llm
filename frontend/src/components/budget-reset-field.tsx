import { Field, FieldLabel } from "@/components/ui/field";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";

const PERIODS = [
  { value: "never", label: "Never" },
  { value: "1 day", label: "Daily" },
  { value: "7 days", label: "Weekly" },
  { value: "1 month", label: "Monthly" },
];

/** How often a budget's spend resets to 0. `value` is the API's `budget_duration`; "" = never. */
export function BudgetResetField({
  id,
  value,
  onChange,
}: {
  id: string;
  value: string;
  onChange: (value: string) => void;
}) {
  // A custom period set through the API (e.g. "30 days") still shows, rather than reading "Never"
  const items =
    value === "" || PERIODS.some((p) => p.value === value)
      ? PERIODS
      : [...PERIODS, { value, label: `Every ${value}` }];
  return (
    <Field>
      <FieldLabel htmlFor={id}>Budget resets</FieldLabel>
      <Select
        items={items}
        value={value || "never"}
        onValueChange={(v) => onChange(v == null || v === "never" ? "" : (v as string))}
      >
        <SelectTrigger id={id}>
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          {items.map((p) => (
            <SelectItem key={p.value} value={p.value}>
              {p.label}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
    </Field>
  );
}
