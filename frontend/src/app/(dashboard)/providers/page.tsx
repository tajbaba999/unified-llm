"use client";

import { useState, type FormEvent } from "react";
import { Plus } from "lucide-react";
import { toast } from "sonner";
import { errorMessage } from "@/api/client";
import {
  useCreateProvider,
  useDeleteProvider,
  useProviders,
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
import { Can, useCan } from "@/lib/permissions";

const kindLabels: Record<ProviderKind, string> = {
  openai_compatible: "OpenAI-compatible",
  anthropic: "Anthropic",
};
const kindItems = (Object.keys(kindLabels) as ProviderKind[]).map((value) => ({
  value,
  label: kindLabels[value],
}));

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
            Where requests go: OpenAI, Anthropic and compatible servers. API keys are stored
            encrypted — only the last 4 characters are ever shown.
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

function ProviderDialog({ provider }: { provider?: Provider }) {
  const editing = !!provider;
  const [open, setOpen] = useState(false);
  const [name, setName] = useState(provider?.name ?? "");
  const [kind, setKind] = useState<ProviderKind>(provider?.kind ?? "openai_compatible");
  const [baseUrl, setBaseUrl] = useState(provider?.base_url ?? "https://api.openai.com/v1");
  const [apiKey, setApiKey] = useState("");
  const [removeKey, setRemoveKey] = useState(false);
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
      create.reset();
      update.reset();
    }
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
                onValueChange={(k) => k && setKind(k as ProviderKind)}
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
            </Field>
            <Field>
              <FieldLabel htmlFor="provider-key">API key</FieldLabel>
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
