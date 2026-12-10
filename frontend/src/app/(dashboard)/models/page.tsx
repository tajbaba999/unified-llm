"use client";

import { useMemo, useState, type FormEvent } from "react";
import { Plus } from "lucide-react";
import { toast } from "sonner";
import { errorMessage } from "@/api/client";
import {
  useCreateDeployment,
  useDeleteDeployment,
  useDeployments,
  useUpdateDeployment,
  type Deployment,
} from "@/api/queries/deployments";
import {
  useCreateModel,
  useDeleteModel,
  useModels,
  useUpdateModel,
  type LlmModel,
} from "@/api/queries/models";
import { useProviders } from "@/api/queries/providers";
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
import { formatMoney, optionalNumber, splitList } from "@/lib/format";
import { Can, useCan } from "@/lib/permissions";

type ProviderOption = { id: number; name: string };

function useProviderName(providers: ProviderOption[]) {
  return useMemo(() => {
    const map = new Map(providers.map((p) => [p.id, p.name]));
    return (id: number) => map.get(id) ?? `Provider #${id}`;
  }, [providers]);
}

export default function ModelsPage() {
  if (!useCan("settings:read")) return <NoAccess />;
  return <Models />;
}

function Models() {
  const canWrite = useCan("settings:write");
  const { data: models, isPending, isError, refetch } = useModels();
  const { data: providers } = useProviders();
  const update = useUpdateModel();

  function toggle(model: LlmModel) {
    update.mutate(
      { id: model.id, enabled: !model.enabled },
      {
        onSuccess: () => toast.success(`${model.name} ${model.enabled ? "disabled" : "enabled"}`),
        onError: (error) => toast.error(errorMessage(error)),
      },
    );
  }

  return (
    <div className="space-y-6">
      <div className="flex items-start justify-between gap-4">
        <div>
          <h1 className="text-2xl font-semibold">Models</h1>
          <p className="text-sm text-muted-foreground">
            The catalog callers pick from. <span className="font-mono text-xs">name</span> is what
            goes in a request&apos;s <span className="font-mono text-xs">model</span> and in
            allow-lists. Each model is served by one or more deployments.
          </p>
        </div>
        <Can permission="settings:write">
          <ModelDialog providers={providers ?? []} />
        </Can>
      </div>

      {isPending ? (
        <Skeleton className="h-32 w-full" />
      ) : isError ? (
        <p className="text-destructive">
          Failed to load models.{" "}
          <Button variant="link" onClick={() => refetch()}>
            Retry
          </Button>
        </p>
      ) : models.length === 0 ? (
        <p className="text-muted-foreground">
          No models yet.{" "}
          {canWrite && (providers?.length ? "Add one above." : "Add a provider first.")}
        </p>
      ) : (
        <Table>
          <TableHeader>
            <TableRow>
              <TableHead>Name</TableHead>
              <TableHead>Deployments</TableHead>
              <TableHead>Fallbacks</TableHead>
              <TableHead className="text-right">In $/Mtok</TableHead>
              <TableHead className="text-right">Out $/Mtok</TableHead>
              <TableHead>Status</TableHead>
              {canWrite && <TableHead className="w-0" />}
            </TableRow>
          </TableHeader>
          <TableBody>
            {models.map((model) => (
              <TableRow key={model.id}>
                <TableCell className="font-mono text-xs font-medium">{model.name}</TableCell>
                <TableCell>
                  <DeploymentsDialog
                    model={model}
                    providers={providers ?? []}
                    canWrite={canWrite}
                  />
                </TableCell>
                <TableCell className="text-muted-foreground">
                  {model.fallbacks.length ? model.fallbacks.join(", ") : "—"}
                </TableCell>
                <TableCell className="text-right tabular-nums">
                  {formatMoney(model.input_cost_per_mtok)}
                </TableCell>
                <TableCell className="text-right tabular-nums">
                  {formatMoney(model.output_cost_per_mtok)}
                </TableCell>
                <TableCell>
                  <Badge variant={model.enabled ? "secondary" : "outline"}>
                    {model.enabled ? "Enabled" : "Disabled"}
                  </Badge>
                </TableCell>
                {canWrite && (
                  <TableCell className="flex justify-end gap-1">
                    <Button
                      variant="ghost"
                      size="sm"
                      disabled={update.isPending}
                      onClick={() => toggle(model)}
                    >
                      {model.enabled ? "Disable" : "Enable"}
                    </Button>
                    <ModelDialog providers={providers ?? []} model={model} />
                    <DeleteModelButton model={model} />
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

function ModelDialog({ providers, model }: { providers: ProviderOption[]; model?: LlmModel }) {
  const editing = !!model;
  const [open, setOpen] = useState(false);
  const [name, setName] = useState(model?.name ?? "");
  const [providerId, setProviderId] = useState<number | null>(providers[0]?.id ?? null);
  const [upstream, setUpstream] = useState("");
  const [fallbacks, setFallbacks] = useState((model?.fallbacks ?? []).join(", "));
  const [inCost, setInCost] = useState(model?.input_cost_per_mtok?.toString() ?? "");
  const [outCost, setOutCost] = useState(model?.output_cost_per_mtok?.toString() ?? "");
  const create = useCreateModel();
  const update = useUpdateModel();
  const pending = create.isPending || update.isPending;
  const error = create.error ?? update.error;

  const providerItems = providers.map((p) => ({ value: p.id, label: p.name }));

  function onOpenChange(next: boolean) {
    setOpen(next);
    if (!next) {
      setName(model?.name ?? "");
      setProviderId(providers[0]?.id ?? null);
      setUpstream("");
      setFallbacks((model?.fallbacks ?? []).join(", "));
      setInCost(model?.input_cost_per_mtok?.toString() ?? "");
      setOutCost(model?.output_cost_per_mtok?.toString() ?? "");
      create.reset();
      update.reset();
    }
  }

  function onSubmit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    const prices = {
      fallbacks: splitList(fallbacks),
      input_cost_per_mtok: optionalNumber(inCost),
      output_cost_per_mtok: optionalNumber(outCost),
    };
    const done = () => {
      toast.success(`${name.trim()} saved`);
      onOpenChange(false);
    };
    if (editing) {
      update.mutate({ id: model.id, ...prices }, { onSuccess: done });
    } else {
      if (providerId == null) return;
      create.mutate(
        {
          name: name.trim(),
          provider_id: providerId,
          upstream_model: upstream.trim(),
          ...prices,
        },
        { onSuccess: done },
      );
    }
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogTrigger
        render={editing ? <Button variant="ghost" size="sm" /> : <Button disabled={!providers.length} />}
      >
        {editing ? "Edit" : <><Plus />Add model</>}
      </DialogTrigger>
      <DialogContent>
        <form onSubmit={onSubmit}>
          <FieldGroup>
            <DialogHeader>
              <DialogTitle>{editing ? "Edit model" : "Add model"}</DialogTitle>
              <DialogDescription>
                {editing
                  ? "Change prices and fallbacks. Providers live under Deployments."
                  : "Give it a name callers will use, e.g. openai/gpt-4o-mini, and its first provider."}
              </DialogDescription>
            </DialogHeader>
            <Field>
              <FieldLabel htmlFor="model-name">Name</FieldLabel>
              <Input
                id="model-name"
                className="font-mono"
                placeholder="openai/gpt-4o-mini"
                value={name}
                onChange={(e) => setName(e.target.value)}
                disabled={editing}
                required
              />
            </Field>
            {!editing && (
              <>
                <Field>
                  <FieldLabel htmlFor="model-provider">Provider</FieldLabel>
                  <Select
                    items={providerItems}
                    value={providerId ?? undefined}
                    onValueChange={(id) => id != null && setProviderId(id as number)}
                  >
                    <SelectTrigger id="model-provider">
                      <SelectValue placeholder="Pick a provider" />
                    </SelectTrigger>
                    <SelectContent>
                      {providerItems.map((p) => (
                        <SelectItem key={p.value} value={p.value}>
                          {p.label}
                        </SelectItem>
                      ))}
                    </SelectContent>
                  </Select>
                </Field>
                <Field>
                  <FieldLabel htmlFor="model-upstream">Upstream model</FieldLabel>
                  <Input
                    id="model-upstream"
                    className="font-mono"
                    placeholder="gpt-4o-mini"
                    value={upstream}
                    onChange={(e) => setUpstream(e.target.value)}
                    required
                  />
                </Field>
              </>
            )}
            <Field>
              <FieldLabel htmlFor="model-fallbacks">Fallbacks</FieldLabel>
              <Input
                id="model-fallbacks"
                className="font-mono"
                placeholder="comma-separated model names, tried in order"
                value={fallbacks}
                onChange={(e) => setFallbacks(e.target.value)}
              />
            </Field>
            <div className="grid grid-cols-2 gap-4">
              <Field>
                <FieldLabel htmlFor="model-in">Input $ / 1M tokens</FieldLabel>
                <Input
                  id="model-in"
                  type="number"
                  step="any"
                  min="0"
                  placeholder="optional"
                  value={inCost}
                  onChange={(e) => setInCost(e.target.value)}
                />
              </Field>
              <Field>
                <FieldLabel htmlFor="model-out">Output $ / 1M tokens</FieldLabel>
                <Input
                  id="model-out"
                  type="number"
                  step="any"
                  min="0"
                  placeholder="optional"
                  value={outCost}
                  onChange={(e) => setOutCost(e.target.value)}
                />
              </Field>
            </div>
            {error && (
              <p role="alert" className="text-sm text-destructive">
                {errorMessage(error, "A model with that name already exists.")}
              </p>
            )}
            <DialogFooter>
              <DialogClose render={<Button variant="outline" />}>Cancel</DialogClose>
              <Button type="submit" disabled={pending}>
                {pending ? "Saving…" : editing ? "Save" : "Add model"}
              </Button>
            </DialogFooter>
          </FieldGroup>
        </form>
      </DialogContent>
    </Dialog>
  );
}

function DeploymentsDialog({
  model,
  providers,
  canWrite,
}: {
  model: LlmModel;
  providers: ProviderOption[];
  canWrite: boolean;
}) {
  const [open, setOpen] = useState(false);
  const [editing, setEditing] = useState<Deployment | "new" | null>(null);
  const { data: deployments, isPending, isError, refetch } = useDeployments(model.id, open);
  const providerName = useProviderName(providers);
  const del = useDeleteDeployment(model.id);
  const update = useUpdateDeployment(model.id);

  function onOpenChange(next: boolean) {
    setOpen(next);
    if (!next) setEditing(null);
  }

  function toggle(dep: Deployment) {
    update.mutate(
      { dep_id: dep.id, enabled: !dep.enabled },
      { onError: (error) => toast.error(errorMessage(error)) },
    );
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogTrigger render={<Button variant="outline" size="sm" />}>Deployments</DialogTrigger>
      <DialogContent className="sm:max-w-2xl">
        <DialogHeader>
          <DialogTitle className="font-mono text-base">{model.name}</DialogTitle>
          <DialogDescription>
            Backends serving this model. Traffic is split by weight; a failing one is benched
            briefly, then retried.
          </DialogDescription>
        </DialogHeader>

        {isPending ? (
          <Skeleton className="h-24 w-full" />
        ) : isError ? (
          <p className="text-destructive">
            Failed to load.{" "}
            <Button variant="link" onClick={() => refetch()}>
              Retry
            </Button>
          </p>
        ) : (
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>Provider</TableHead>
                <TableHead>Upstream</TableHead>
                <TableHead className="text-right">Weight</TableHead>
                <TableHead>Status</TableHead>
                {canWrite && <TableHead className="w-0" />}
              </TableRow>
            </TableHeader>
            <TableBody>
              {deployments.map((dep) => {
                const coolingDown = dep.cooldown_until != null && new Date(dep.cooldown_until) > new Date();
                return (
                  <TableRow key={dep.id}>
                    <TableCell>{providerName(dep.provider_id)}</TableCell>
                    <TableCell className="font-mono text-xs">{dep.upstream_model}</TableCell>
                    <TableCell className="text-right tabular-nums">{dep.weight}</TableCell>
                    <TableCell>
                      {!dep.enabled ? (
                        <Badge variant="outline">Disabled</Badge>
                      ) : coolingDown ? (
                        <Badge variant="outline">Cooling down</Badge>
                      ) : (
                        <Badge variant="secondary">Active</Badge>
                      )}
                    </TableCell>
                    {canWrite && (
                      <TableCell className="flex justify-end gap-1">
                        <Button variant="ghost" size="sm" disabled={update.isPending} onClick={() => toggle(dep)}>
                          {dep.enabled ? "Disable" : "Enable"}
                        </Button>
                        <Button variant="ghost" size="sm" onClick={() => setEditing(dep)}>
                          Edit
                        </Button>
                        <Button
                          variant="ghost"
                          size="sm"
                          className="text-destructive"
                          disabled={del.isPending || deployments.length <= 1}
                          title={deployments.length <= 1 ? "A model needs at least one deployment" : undefined}
                          onClick={() =>
                            del.mutate(dep.id, {
                              onSuccess: () => toast.success("Deployment removed"),
                              onError: (error) => toast.error(errorMessage(error)),
                            })
                          }
                        >
                          Delete
                        </Button>
                      </TableCell>
                    )}
                  </TableRow>
                );
              })}
              {deployments.length === 0 && (
                <TableRow>
                  <TableCell colSpan={canWrite ? 5 : 4} className="text-muted-foreground">
                    No deployments — this model can&apos;t serve requests until you add one.
                  </TableCell>
                </TableRow>
              )}
            </TableBody>
          </Table>
        )}

        {canWrite &&
          (editing ? (
            <DeploymentForm
              modelId={model.id}
              providers={providers}
              deployment={editing === "new" ? undefined : editing}
              onDone={() => setEditing(null)}
            />
          ) : (
            <Button variant="outline" size="sm" className="self-start" onClick={() => setEditing("new")}>
              <Plus />
              Add deployment
            </Button>
          ))}
      </DialogContent>
    </Dialog>
  );
}

function DeploymentForm({
  modelId,
  providers,
  deployment,
  onDone,
}: {
  modelId: number;
  providers: ProviderOption[];
  deployment?: Deployment;
  onDone: () => void;
}) {
  const editing = !!deployment;
  const [providerId, setProviderId] = useState<number | null>(
    deployment?.provider_id ?? providers[0]?.id ?? null,
  );
  const [upstream, setUpstream] = useState(deployment?.upstream_model ?? "");
  const [weight, setWeight] = useState((deployment?.weight ?? 1).toString());
  const create = useCreateDeployment(modelId);
  const update = useUpdateDeployment(modelId);
  const pending = create.isPending || update.isPending;
  const error = create.error ?? update.error;
  const providerItems = providers.map((p) => ({ value: p.id, label: p.name }));

  function onSubmit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    if (providerId == null) return;
    const body = {
      provider_id: providerId,
      upstream_model: upstream.trim(),
      weight: Math.max(0, Number(weight) || 0),
    };
    const done = () => {
      toast.success(editing ? "Deployment saved" : "Deployment added");
      onDone();
    };
    if (editing) {
      update.mutate({ dep_id: deployment.id, ...body }, { onSuccess: done });
    } else {
      create.mutate(body, { onSuccess: done });
    }
  }

  return (
    <form onSubmit={onSubmit} className="rounded-md border p-4">
      <FieldGroup>
        <div className="grid grid-cols-[1fr_1fr_6rem] gap-3">
          <Field>
            <FieldLabel htmlFor="dep-provider">Provider</FieldLabel>
            <Select
              items={providerItems}
              value={providerId ?? undefined}
              onValueChange={(id) => id != null && setProviderId(id as number)}
            >
              <SelectTrigger id="dep-provider">
                <SelectValue placeholder="Provider" />
              </SelectTrigger>
              <SelectContent>
                {providerItems.map((p) => (
                  <SelectItem key={p.value} value={p.value}>
                    {p.label}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </Field>
          <Field>
            <FieldLabel htmlFor="dep-upstream">Upstream</FieldLabel>
            <Input
              id="dep-upstream"
              className="font-mono"
              placeholder="gpt-4o-mini"
              value={upstream}
              onChange={(e) => setUpstream(e.target.value)}
              required
            />
          </Field>
          <Field>
            <FieldLabel htmlFor="dep-weight">Weight</FieldLabel>
            <Input
              id="dep-weight"
              type="number"
              min="0"
              step="1"
              value={weight}
              onChange={(e) => setWeight(e.target.value)}
            />
          </Field>
        </div>
        {error && (
          <p role="alert" className="text-sm text-destructive">
            {errorMessage(error)}
          </p>
        )}
        <div className="flex justify-end gap-2">
          <Button type="button" variant="outline" size="sm" onClick={onDone}>
            Cancel
          </Button>
          <Button type="submit" size="sm" disabled={pending}>
            {pending ? "Saving…" : editing ? "Save" : "Add"}
          </Button>
        </div>
      </FieldGroup>
    </form>
  );
}

function DeleteModelButton({ model }: { model: LlmModel }) {
  const [open, setOpen] = useState(false);
  const del = useDeleteModel();

  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DialogTrigger render={<Button variant="ghost" size="sm" className="text-destructive" />}>
        Delete
      </DialogTrigger>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Delete “{model.name}”?</DialogTitle>
          <DialogDescription>
            Callers using this model name will get an error. This can&apos;t be undone.
          </DialogDescription>
        </DialogHeader>
        <DialogFooter>
          <DialogClose render={<Button variant="outline" />}>Cancel</DialogClose>
          <Button
            variant="destructive"
            disabled={del.isPending}
            onClick={() =>
              del.mutate(model.id, {
                onSuccess: () => {
                  setOpen(false);
                  toast.success(`“${model.name}” deleted`);
                },
                onError: (error) => toast.error(errorMessage(error)),
              })
            }
          >
            Delete model
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
