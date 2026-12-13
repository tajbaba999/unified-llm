"use client";

import { useGuardrails, type GuardrailConfig, type PiiEntity } from "@/api/queries/guardrails";
import { FieldDescription, FieldLegend, FieldSet } from "@/components/ui/field";
import { useCan } from "@/lib/permissions";

export const entityLabels: Record<PiiEntity, string> = {
  email: "email addresses",
  phone: "phone numbers",
  credit_card: "card numbers",
  ssn: "US Social Security numbers",
  ip_address: "IP addresses",
  secret: "API keys, tokens and private keys",
};

/** One line on what a guardrail does, e.g. "Masks email addresses, phone numbers" */
export function guardrailSummary(config: GuardrailConfig): string {
  const verb = (action: "mask" | "block") => (action === "mask" ? "Masks" : "Blocks");
  switch (config.kind) {
    case "pii":
      return `${verb(config.action)} ${config.entities.map((e) => entityLabels[e]).join(", ")}`;
    case "keywords": {
      const n = (config.words?.length ?? 0) + (config.patterns?.length ?? 0);
      return `${verb(config.action)} ${n} word${n === 1 ? "" : "s"} or pattern${n === 1 ? "" : "s"}`;
    }
    case "moderation":
      return `Blocks what ${config.model} flags`;
  }
}

/** Tick the guardrails a key or team gets; ones on for everyone show ticked and fixed */
export function GuardrailPicker({
  value,
  onChange,
  note,
}: {
  value: string[];
  onChange: (names: string[]) => void;
  note?: string;
}) {
  const { data: guardrails } = useGuardrails(useCan("settings:read"));
  if (!guardrails?.length) return null;
  return (
    <FieldSet className="gap-2">
      <FieldLegend variant="label">Guardrails</FieldLegend>
      {note && <FieldDescription>{note}</FieldDescription>}
      {guardrails.map((g) => (
        <label key={g.id} className="flex items-start gap-2 text-sm">
          <input
            type="checkbox"
            className="mt-1"
            checked={g.default_on || value.includes(g.name)}
            disabled={g.default_on}
            onChange={(e) =>
              onChange(e.target.checked ? [...value, g.name] : value.filter((n) => n !== g.name))
            }
          />
          <span>
            <span className="font-mono">{g.name}</span>
            <span className="text-muted-foreground">
              {" · "}
              {g.default_on ? "on for everyone" : guardrailSummary(g.config)}
            </span>
          </span>
        </label>
      ))}
    </FieldSet>
  );
}
