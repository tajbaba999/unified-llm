"use client";

import { useState, type FormEvent } from "react";
import { CircleCheck, CircleX, LoaderCircle, Plus } from "lucide-react";
import { toast } from "sonner";
import { errorMessage } from "@/api/client";
import {
  useCreateProvider,
  useDeleteProvider,
  useProviders,
  useTestProvider,
  useUpdateProvider,
  type NewProvider,
  type Provider,
  type ProviderKind,
} from "@/api/queries/providers";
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
import { Field, FieldGroup, FieldLabel } from "@/components/ui/field";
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
import { formatDateTime, formatLatency } from "@/lib/format";
import { Can, useCan } from "@/lib/permissions";

const kindLabels: Record<ProviderKind, string> = {
  openai_compatible: "OpenAI-compatible",
  anthropic: "Anthropic",
  bedrock: "Amazon Bedrock",
  vertex: "Google Vertex AI",
};
const kindItems = (Object.keys(kindLabels) as ProviderKind[]).map((value) => ({
  value,
  label: kindLabels[value],
}));

const kindHints: Partial<Record<ProviderKind, string>> = {
  bedrock:
    "Key: a Bedrock API key. Claude model IDs (us.anthropic.claude-…) use Bedrock's own API, other models its OpenAI-compatible one.",
  vertex:
    "Key: a service-account key (JSON) with the Vertex AI User role. Claude models (claude-…@date) use Vertex's own API, Gemini (google/gemini-…) its OpenAI-compatible one. For the global region use https://aiplatform.googleapis.com/v1/projects/PROJECT/locations/global.",
};

// Fill the form for a common provider; anything else is "OpenAI-compatible" with its own URL
const presets: { label: string; kind: ProviderKind; baseUrl: string; hint?: string }[] = [
  { label: "OpenAI", kind: "openai_compatible", baseUrl: "https://api.openai.com/v1" },
  { label: "Anthropic", kind: "anthropic", baseUrl: "https://api.anthropic.com/v1" },
  {
    label: "Azure OpenAI",
    kind: "openai_compatible",
    baseUrl: "https://YOUR-RESOURCE.openai.azure.com/openai/v1",
    hint: "Use your resource's key. A model's provider model name is your Azure deployment name.",
  },
  {
    label: "Google Gemini",
    kind: "openai_compatible",
    baseUrl: "https://generativelanguage.googleapis.com/v1beta/openai",
    hint: "Use a Gemini API key from Google AI Studio. Model names like gemini-2.5-flash.",
  },
  {
    label: "Amazon Bedrock",
    kind: "bedrock",
    baseUrl: "https://bedrock-runtime.us-east-1.amazonaws.com",
  },
  {
    label: "Google Vertex AI",
    kind: "vertex",
    baseUrl:
      "https://us-central1-aiplatform.googleapis.com/v1/projects/YOUR-PROJECT/locations/us-central1",
  },
];
const presetItems = presets.map((p) => ({ value: p.label, label: p.label }));

export default function ProvidersPage() {
  if (!useCan("settings:read")) return <NoAccess />;
  return <Providers />;
}

function Providers() {
  const canWrite = useCan("settings:write");
  const { data: providers, isPending, isError, refetch } = useProviders();
  const update = useUpdateProvider();

  function toggle(provider: Provider) {
    update.mutate(
      { id: provider.id, enabled: !provider.enabled },
      {
        onSuccess: () =>
          toast.success(`${provider.name} ${provider.enabled ? "disabled" : "enabled"}`),
        onError: (error) => toast.error(errorMessage(error)),
      },
    );
  }

  return (
    <div className="space-y-6">
      <div className="flex items-start justify-between gap-4">
        <div>
          <h1 className="text-2xl font-semibold">Providers</h1>
          <p className="text-sm text-muted-foreground">
            Where requests go: OpenAI, Anthropic, Azure, Gemini, Bedrock, Vertex and
            compatible servers. Keys are stored encrypted — only the last 4 characters are ever
            shown.
          </p>
        </div>
        <Can permission="settings:write">
          <ProviderDialog />
        </Can>
      </div>

      {isPending ? (
        <Skeleton className="h-32 w-full" />
      ) : isError ? (
        <p className="text-destructive">
          Failed to load providers.{" "}
          <Button variant="link" onClick={() => refetch()}>
            Retry
          </Button>
        </p>
      ) : providers.length === 0 ? (
        <p className="text-muted-foreground">No providers yet.</p>
      ) : (
        <Table>
          <TableHeader>
            <TableRow>
              <TableHead>Name</TableHead>
              <TableHead>Kind</TableHead>
              <TableHead>Base URL</TableHead>
              <TableHead>API key</TableHead>
              <TableHead>Status</TableHead>
              <TableHead>Health</TableHead>
              {canWrite && <TableHead className="w-0" />}
            </TableRow>
          </TableHeader>
          <TableBody>
            {providers.map((provider) => (
              <TableRow key={provider.id}>
                <TableCell className="font-medium">{provider.name}</TableCell>
                <TableCell>{kindLabels[provider.kind]}</TableCell>
                <TableCell className="font-mono text-xs">{provider.base_url}</TableCell>
                <TableCell className="font-mono text-xs">
                  {provider.api_key_last4 ? `••••${provider.api_key_last4}` : "none"}
                </TableCell>
                <TableCell>
                  <Badge variant={provider.enabled ? "secondary" : "outline"}>
                    {provider.enabled ? "Enabled" : "Disabled"}
                  </Badge>
                </TableCell>
                <TableCell>
                  <ProviderHealth provider={provider} />
                </TableCell>
                {canWrite && (
                  <TableCell className="flex justify-end gap-1">
                    <Button
                      variant="ghost"
                      size="sm"
                      disabled={update.isPending}
                      onClick={() => toggle(provider)}
                    >
                      {provider.enabled ? "Disable" : "Enable"}
                    </Button>
                    <TestProviderButton provider={provider} />
                    <ProviderDialog provider={provider} />
                    <DeleteProviderButton provider={provider} />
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

function ProviderHealth({ provider }: { provider: Provider }) {
  const ok = provider.last_test_ok;
  const title = provider.last_tested_at
    ? `Last tested ${formatDateTime(provider.last_tested_at)}`
    : "Never tested";
  if (ok == null)
    return (
      <span className="text-xs text-muted-foreground" title={title}>
        Untested
      </span>
    );
  return ok ? (
    <span className="flex items-center gap-1 text-xs text-green-600" title={title}>
      <CircleCheck className="size-4" /> Healthy
    </span>
  ) : (
    <span className="flex items-center gap-1 text-xs text-red-600" title={title}>
      <CircleX className="size-4" /> Failing
    </span>
  );
}

function ProviderDialog({ provider }: { provider?: Provider }) {
  const editing = !!provider;
  const [open, setOpen] = useState(false);
  const [name, setName] = useState(provider?.name ?? "");
  const [kind, setKind] = useState<ProviderKind>(provider?.kind ?? "openai_compatible");
  const [baseUrl, setBaseUrl] = useState(provider?.base_url ?? "https://api.openai.com/v1");
  const [apiKey, setApiKey] = useState("");
  const [removeKey, setRemoveKey] = useState(false);
  const [presetHint, setPresetHint] = useState<string>();
  const hint = presetHint ?? kindHints[kind];
  const create = useCreateProvider();
  const update = useUpdateProvider();
  const pending = create.isPending || update.isPending;
  const error = create.error ?? update.error;

  function onOpenChange(next: boolean) {
    setOpen(next);
    if (!next) {
      setName(provider?.name ?? "");
      setKind(provider?.kind ?? "openai_compatible");
      setBaseUrl(provider?.base_url ?? "https://api.openai.com/v1");
      setApiKey("");
      setRemoveKey(false);
      setPresetHint(undefined);
      create.reset();
      update.reset();
    }
  }

  function applyPreset(label: string) {
    const preset = presets.find((p) => p.label === label);
    if (!preset) return;
    setKind(preset.kind);
    setBaseUrl(preset.baseUrl);
    setPresetHint(preset.hint);
    if (!name.trim()) setName(label.toLowerCase().replace(/ /g, "-"));
  }

  function onSubmit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    const base: NewProvider = { name: name.trim(), kind, base_url: baseUrl.trim() };
    if (editing) {
      update.mutate(
        {
          id: provider.id,
          ...base,
          api_key: removeKey ? "" : apiKey.trim() || undefined,
        },
        {
          onSuccess: () => {
            toast.success(`${base.name} saved`);
            onOpenChange(false);
          },
        },
      );
    } else {
      create.mutate(
        { ...base, api_key: apiKey.trim() || undefined },
        {
          onSuccess: () => {
            toast.success(`${base.name} added`);
            onOpenChange(false);
          },
        },
      );
    }
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogTrigger render={editing ? <Button variant="ghost" size="sm" /> : <Button />}>
        {editing ? "Edit" : <><Plus />Add provider</>}
      </DialogTrigger>
      <DialogContent>
        <form onSubmit={onSubmit}>
          <FieldGroup>
            <DialogHeader>
              <DialogTitle>{editing ? "Edit provider" : "Add provider"}</DialogTitle>
              <DialogDescription>
                The base URL goes up to the version, e.g. https://api.openai.com/v1
              </DialogDescription>
            </DialogHeader>
            {!editing && (
              <Field>
                <FieldLabel htmlFor="provider-preset">Start from</FieldLabel>
                <Select items={presetItems} onValueChange={(v) => v && applyPreset(v as string)}>
                  <SelectTrigger id="provider-preset">
                    <SelectValue placeholder="Pick a provider to fill in its URL" />
                  </SelectTrigger>
                  <SelectContent>
                    {presetItems.map((p) => (
                      <SelectItem key={p.value} value={p.value}>
                        {p.label}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              </Field>
            )}
            <Field>
              <FieldLabel htmlFor="provider-name">Name</FieldLabel>
              <Input
                id="provider-name"
                placeholder="e.g. openai"
                value={name}
                onChange={(e) => setName(e.target.value)}
                required
              />
            </Field>
            <Field>
              <FieldLabel htmlFor="provider-kind">Kind</FieldLabel>
              <Select
                items={kindItems}
                value={kind}
                onValueChange={(k) => {
                  if (!k) return;
                  setKind(k as ProviderKind);
                  setPresetHint(undefined);
                }}
              >
                <SelectTrigger id="provider-kind">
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
            <Field>
              <FieldLabel htmlFor="provider-url">Base URL</FieldLabel>
              <Input
                id="provider-url"
                type="url"
                placeholder="https://api.openai.com/v1"
                value={baseUrl}
                onChange={(e) => setBaseUrl(e.target.value)}
                required
              />
              {hint && <p className="text-sm text-muted-foreground">{hint}</p>}
            </Field>
            <Field>
              <FieldLabel htmlFor="provider-key">
                {kind === "vertex" ? "Service-account key (JSON)" : "API key"}
              </FieldLabel>
              {kind === "vertex" ? (
                // The whole downloaded JSON file; stored encrypted like any key
                <textarea
                  id="provider-key"
                  rows={4}
                  spellCheck={false}
                  autoComplete="off"
                  className="w-full min-w-0 rounded-lg border border-input bg-transparent px-2.5 py-1.5 font-mono text-xs transition-colors outline-none placeholder:text-muted-foreground focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 disabled:cursor-not-allowed disabled:opacity-50 dark:bg-input/30"
                  placeholder={
                    editing && provider.api_key_last4
                      ? "Leave blank to keep the current key"
                      : '{ "type": "service_account", … }'
                  }
                  value={apiKey}
                  onChange={(e) => setApiKey(e.target.value)}
                  disabled={removeKey}
                />
              ) : (
                <Input
                  id="provider-key"
                  type="password"
                  autoComplete="off"
                  placeholder={
                    editing
                      ? provider.api_key_last4
                        ? "Leave blank to keep the current key"
                        : "No key stored"
                      : "Leave blank for servers with no key"
                  }
                  value={apiKey}
                  onChange={(e) => setApiKey(e.target.value)}
                  disabled={removeKey}
                />
              )}
              {editing && provider.api_key_last4 && (
                <label className="flex items-center gap-2 text-sm text-muted-foreground">
                  <input
                    type="checkbox"
                    checked={removeKey}
                    onChange={(e) => setRemoveKey(e.target.checked)}
                  />
                  Remove the stored key
                </label>
              )}
            </Field>
            {error && (
              <p role="alert" className="text-sm text-destructive">
                {errorMessage(error, "A provider with that name already exists.")}
              </p>
            )}
            <DialogFooter>
              <DialogClose render={<Button variant="outline" />}>Cancel</DialogClose>
              <Button type="submit" disabled={pending}>
                {pending ? "Saving…" : editing ? "Save" : "Add provider"}
              </Button>
            </DialogFooter>
          </FieldGroup>
        </form>
      </DialogContent>
    </Dialog>
  );
}

function DeleteProviderButton({ provider }: { provider: Provider }) {
  const [open, setOpen] = useState(false);
  const del = useDeleteProvider();

  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DialogTrigger render={<Button variant="ghost" size="sm" className="text-destructive" />}>
        Delete
      </DialogTrigger>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Delete “{provider.name}”?</DialogTitle>
          <DialogDescription>
            This can&apos;t be undone. A provider still used by any model can&apos;t be deleted.
          </DialogDescription>
        </DialogHeader>
        <DialogFooter>
          <DialogClose render={<Button variant="outline" />}>Cancel</DialogClose>
          <Button
            variant="destructive"
            disabled={del.isPending}
            onClick={() =>
              del.mutate(provider.id, {
                onSuccess: () => {
                  setOpen(false);
                  toast.success(`“${provider.name}” deleted`);
                },
                onError: (error) => toast.error(errorMessage(error)),
              })
            }
          >
            Delete provider
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

/** Tries every model on the provider, so a bad key or model name shows before a demo does */
function TestProviderButton({ provider }: { provider: Provider }) {
  const test = useTestProvider();
  const run = () => test.mutate(provider.id);
  const failed = test.data?.filter((c) => c.error).length ?? 0;

  return (
    <Dialog onOpenChange={(open) => open && run()}>
      <DialogTrigger render={<Button variant="ghost" size="sm" />}>Test</DialogTrigger>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Test “{provider.name}”</DialogTitle>
          <DialogDescription>
            Sends each model on this provider a tiny real request with its key. Costs a few
            tokens per model; isn&apos;t logged or charged to anyone.
          </DialogDescription>
        </DialogHeader>
        {test.isPending ? (
          <p className="flex items-center gap-2 text-sm text-muted-foreground">
            <LoaderCircle className="size-4 animate-spin" />
            Testing…
          </p>
        ) : test.isError ? (
          <p className="text-sm text-destructive">{errorMessage(test.error)}</p>
        ) : test.data?.length === 0 ? (
          <p className="text-sm text-muted-foreground">
            No models use this provider yet. Add one on the Models page, then test again.
          </p>
        ) : (
          test.data && (
            <div className="space-y-3">
              <p className="text-sm font-medium">
                {failed === 0
                  ? `All ${test.data.length} model${test.data.length === 1 ? "" : "s"} answered.`
                  : `${failed} of ${test.data.length} failed.`}
              </p>
              <ul className="space-y-2">
                {test.data.map((c) => (
                  <li key={c.model} className="flex gap-2 text-sm">
                    {c.error ? (
                      <CircleX className="mt-0.5 size-4 shrink-0 text-destructive" aria-label="Failed" />
                    ) : (
                      <CircleCheck
                        className="mt-0.5 size-4 shrink-0 text-emerald-600 dark:text-emerald-400"
                        aria-label="Answered"
                      />
                    )}
                    <div className="min-w-0">
                      <span className="font-mono">{c.model}</span>
                      <span className="text-muted-foreground"> · {formatLatency(c.latency_ms)}</span>
                      {c.error && <p className="break-words text-destructive">{c.error}</p>}
                    </div>
                  </li>
                ))}
              </ul>
            </div>
          )
        )}
        <DialogFooter>
          <DialogClose render={<Button variant="outline" />}>Close</DialogClose>
          <Button onClick={run} disabled={test.isPending}>
            Test again
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
