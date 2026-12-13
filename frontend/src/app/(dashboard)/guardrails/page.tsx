"use client";

import { useState, type FormEvent } from "react";
import { Plus } from "lucide-react";
import { toast } from "sonner";
import { errorMessage } from "@/api/client";
import {
  useCreateGuardrail,
  useDeleteGuardrail,
  useGuardrails,
  useUpdateGuardrail,
  type Guardrail,
  type GuardrailAction,
  type GuardrailConfig,
  type PiiEntity,
} from "@/api/queries/guardrails";
import { useModels } from "@/api/queries/models";
import { entityLabels, guardrailSummary } from "@/components/guardrail-picker";
import { NoAccess } from "@/components/no-access";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from "@/components/ui/dialog";
import { Field, FieldGroup, FieldLabel, FieldLegend, FieldSet } from "@/components/ui/field";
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
import { Can, useCan } from "@/lib/permissions";

type Kind = GuardrailConfig["kind"];

const kindLabels: Record<Kind, string> = {
  pii: "Personal data",
  keywords: "Words & patterns",
  moderation: "Moderation model",
};
const kindItems = (Object.keys(kindLabels) as Kind[]).map((value) => ({
  value,
  label: kindLabels[value],
}));
const kindHints: Record<Kind, string> = {
  pii: "Found by pattern inside the gateway: nothing leaves your server.",
  keywords:
    "Words match whole words in any case. Patterns are regular expressions, e.g. \\bPROJ-\\d+ for ticket numbers.",
  moderation:
    "Asks a moderation model from your catalog (e.g. OpenAI's omni-moderation-latest) about every request it applies to, and blocks what it flags. Adds one call per request.",
};

const entities = Object.keys(entityLabels) as PiiEntity[];
const actionItems: { value: GuardrailAction; label: string }[] = [
  { value: "mask", label: "Mask it (e.g. [EMAIL]) and send the request on" },
  { value: "block", label: "Block the request" },
];

const capitalize = (s: string) => s.charAt(0).toUpperCase() + s.slice(1);
const lines = (text: string) =>
  text
    .split("\n")
    .map((l) => l.trim())
    .filter(Boolean);

const textareaClass =
  "w-full min-w-0 rounded-lg border border-input bg-transparent px-2.5 py-1.5 font-mono text-xs transition-colors outline-none placeholder:text-muted-foreground focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 dark:bg-input/30";

export default function GuardrailsPage() {
  if (!useCan("settings:read")) return <NoAccess />;
  return <Guardrails />;
}

function Guardrails() {
  const canWrite = useCan("settings:write");
  const { data: guardrails, isPending, isError, refetch } = useGuardrails();

  return (
    <div className="space-y-6">
      <div className="flex items-start justify-between gap-4">
        <div>
          <h1 className="text-2xl font-semibold">Guardrails</h1>
          <p className="text-sm text-muted-foreground">
            Checks on requests before they reach a provider. Turn one on for everyone, or tick it
            on the keys and teams that need it. Apps can also ask for one per request with{" "}
            <code className="font-mono text-xs">&quot;guardrails&quot;: [&quot;name&quot;]</code>.
          </p>
        </div>
        <Can permission="settings:write">
          <GuardrailDialog />
        </Can>
      </div>

      {isPending ? (
        <Skeleton className="h-32 w-full" />
      ) : isError ? (
        <p className="text-destructive">
          Failed to load guardrails.{" "}
          <Button variant="link" onClick={() => refetch()}>
            Retry
          </Button>
        </p>
      ) : guardrails.length === 0 ? (
        <p className="text-muted-foreground">No guardrails yet.</p>
      ) : (
        <Table>
          <TableHeader>
            <TableRow>
              <TableHead>Name</TableHead>
              <TableHead>Type</TableHead>
              <TableHead>What it does</TableHead>
              <TableHead>Applies to</TableHead>
              {canWrite && <TableHead className="w-0" />}
            </TableRow>
          </TableHeader>
          <TableBody>
            {guardrails.map((g) => (
              <TableRow key={g.id}>
                <TableCell className="font-mono">{g.name}</TableCell>
                <TableCell>{kindLabels[g.config.kind]}</TableCell>
                <TableCell className="whitespace-normal text-muted-foreground">
                  {guardrailSummary(g.config)}
                </TableCell>
                <TableCell>
                  <Badge variant={g.default_on ? "secondary" : "outline"}>
                    {g.default_on ? "Everyone" : "Chosen keys & teams"}
                  </Badge>
                </TableCell>
                {canWrite && (
                  <TableCell className="flex justify-end gap-1">
                    <GuardrailDialog guardrail={g} />
                    <DeleteGuardrailButton guardrail={g} />
                  </TableCell>
                )}
              </TableRow>
            ))}
          </TableBody>
        </Table>
      )}
    </div>
  );
}

function GuardrailDialog({ guardrail }: { guardrail?: Guardrail }) {
  const editing = !!guardrail;
  const c = guardrail?.config;
  const initial = {
    name: guardrail?.name ?? "",
    kind: c?.kind ?? ("pii" as Kind),
    entities: c?.kind === "pii" ? c.entities : entities,
    action: c && c.kind !== "moderation" ? c.action : ("mask" as GuardrailAction),
    words: c?.kind === "keywords" ? (c.words ?? []).join("\n") : "",
    patterns: c?.kind === "keywords" ? (c.patterns ?? []).join("\n") : "",
    model: c?.kind === "moderation" ? c.model : "",
    defaultOn: guardrail?.default_on ?? false,
  };
  const [open, setOpen] = useState(false);
  const [form, setForm] = useState(initial);
  const set = (patch: Partial<typeof initial>) => setForm((f) => ({ ...f, ...patch }));
  const { data: models } = useModels();
  const modelItems = (models ?? []).map((m) => ({ value: m.name, label: m.name }));
  const create = useCreateGuardrail();
  const update = useUpdateGuardrail();
  const pending = create.isPending || update.isPending;
  const error = create.error ?? update.error;

  function onOpenChange(next: boolean) {
    setOpen(next);
    if (!next) {
      setForm(initial);
      create.reset();
      update.reset();
    }
  }

  function config(): GuardrailConfig {
    switch (form.kind) {
      case "pii":
        return { kind: "pii", entities: form.entities, action: form.action };
      case "keywords":
        return {
          kind: "keywords",
          words: lines(form.words),
          patterns: lines(form.patterns),
          action: form.action,
        };
      case "moderation":
        return { kind: "moderation", model: form.model };
    }
  }

  function onSubmit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    const done = () => {
      toast.success(`${form.name.trim()} saved`);
      onOpenChange(false);
    };
    if (editing) {
      update.mutate(
        { id: guardrail.id, config: config(), default_on: form.defaultOn },
        { onSuccess: done },
      );
    } else {
      create.mutate(
        { name: form.name.trim(), config: config(), default_on: form.defaultOn },
        { onSuccess: done },
      );
    }
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogTrigger render={editing ? <Button variant="ghost" size="sm" /> : <Button />}>
        {editing ? "Edit" : <><Plus />Add guardrail</>}
      </DialogTrigger>
      <DialogContent className="sm:max-w-lg">
        <form onSubmit={onSubmit}>
          <FieldGroup>
            <DialogHeader>
              <DialogTitle>{editing ? `Edit “${guardrail.name}”` : "Add guardrail"}</DialogTitle>
              <DialogDescription>{kindHints[form.kind]}</DialogDescription>
            </DialogHeader>
            {!editing && (
              <Field>
                <FieldLabel htmlFor="guardrail-name">Name</FieldLabel>
                <Input
                  id="guardrail-name"
                  className="font-mono"
                  placeholder="e.g. mask-pii"
                  pattern="[A-Za-z0-9._\-]{1,64}"
                  title="Letters, digits, - _ and . (apps use this name)"
                  value={form.name}
                  onChange={(e) => set({ name: e.target.value })}
                  required
                />
              </Field>
            )}
            <Field>
              <FieldLabel htmlFor="guardrail-kind">Type</FieldLabel>
              <Select
                items={kindItems}
                value={form.kind}
                onValueChange={(k) => k && set({ kind: k as Kind })}
              >
                <SelectTrigger id="guardrail-kind">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {kindItems.map((k) => (
                    <SelectItem key={k.value} value={k.value}>
                      {k.label}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </Field>

            {form.kind === "pii" && (
              <FieldSet className="gap-2">
                <FieldLegend variant="label">Look for</FieldLegend>
                {entities.map((entity) => (
                  <label key={entity} className="flex items-center gap-2 text-sm">
                    <input
                      type="checkbox"
                      checked={form.entities.includes(entity)}
                      onChange={(e) =>
                        set({
                          entities: e.target.checked
                            ? [...form.entities, entity]
                            : form.entities.filter((x) => x !== entity),
                        })
                      }
                    />
                    {capitalize(entityLabels[entity])}
                  </label>
                ))}
              </FieldSet>
            )}

            {form.kind === "keywords" && (
              <>
                <Field>
                  <FieldLabel htmlFor="guardrail-words">Words or phrases, one per line</FieldLabel>
                  <textarea
                    id="guardrail-words"
                    rows={4}
                    className={textareaClass}
                    placeholder={"Project Falcon\nconfidential"}
                    value={form.words}
                    onChange={(e) => set({ words: e.target.value })}
                  />
                </Field>
                <Field>
                  <FieldLabel htmlFor="guardrail-patterns">
                    Regular expressions, one per line
                  </FieldLabel>
                  <textarea
                    id="guardrail-patterns"
                    rows={2}
                    className={textareaClass}
                    placeholder={"\\bPROJ-\\d+"}
                    value={form.patterns}
                    onChange={(e) => set({ patterns: e.target.value })}
                  />
                </Field>
              </>
            )}

            {form.kind !== "moderation" && (
              <Field>
                <FieldLabel htmlFor="guardrail-action">When found</FieldLabel>
                <Select
                  items={actionItems}
                  value={form.action}
                  onValueChange={(a) => a && set({ action: a as GuardrailAction })}
                >
                  <SelectTrigger id="guardrail-action">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    {actionItems.map((a) => (
                      <SelectItem key={a.value} value={a.value}>
                        {a.label}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              </Field>
            )}

            {form.kind === "moderation" && (
              <Field>
                <FieldLabel htmlFor="guardrail-model">Moderation model</FieldLabel>
                {modelItems.length ? (
                  <Select
                    items={modelItems}
                    value={form.model || null}
                    onValueChange={(m) => m && set({ model: m as string })}
                  >
                    <SelectTrigger id="guardrail-model">
                      <SelectValue placeholder="Pick a model from your catalog" />
                    </SelectTrigger>
                    <SelectContent>
                      {modelItems.map((m) => (
                        <SelectItem key={m.value} value={m.value}>
                          {m.label}
                        </SelectItem>
                      ))}
                    </SelectContent>
                  </Select>
                ) : (
                  <p className="text-sm text-muted-foreground">
                    Add a moderation model on the Models page first.
                  </p>
                )}
              </Field>
            )}

            <label className="flex items-center gap-2 text-sm">
              <input
                type="checkbox"
                checked={form.defaultOn}
                onChange={(e) => set({ defaultOn: e.target.checked })}
              />
              On for every request (otherwise only for the keys and teams you tick it on)
            </label>
            {error && (
              <p role="alert" className="text-sm text-destructive">
                {errorMessage(error, "A guardrail with that name already exists.")}
              </p>
            )}
            <DialogFooter>
              <DialogClose render={<Button variant="outline" />}>Cancel</DialogClose>
              <Button type="submit" disabled={pending}>
                {pending ? "Saving…" : editing ? "Save" : "Add guardrail"}
              </Button>
            </DialogFooter>
          </FieldGroup>
        </form>
      </DialogContent>
    </Dialog>
  );
}

function DeleteGuardrailButton({ guardrail }: { guardrail: Guardrail }) {
  const [open, setOpen] = useState(false);
  const del = useDeleteGuardrail();

  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DialogTrigger render={<Button variant="ghost" size="sm" className="text-destructive" />}>
        Delete
      </DialogTrigger>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Delete “{guardrail.name}”?</DialogTitle>
          <DialogDescription>
            Keys and teams that use it stop using it, and requests that ask for it by name get an
            error. This can&apos;t be undone.
          </DialogDescription>
        </DialogHeader>
        <DialogFooter>
          <DialogClose render={<Button variant="outline" />}>Cancel</DialogClose>
          <Button
            variant="destructive"
            disabled={del.isPending}
            onClick={() =>
              del.mutate(guardrail.id, {
                onSuccess: () => {
                  setOpen(false);
                  toast.success(`“${guardrail.name}” deleted`);
                },
                onError: (error) => toast.error(errorMessage(error)),
              })
            }
          >
            Delete guardrail
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
