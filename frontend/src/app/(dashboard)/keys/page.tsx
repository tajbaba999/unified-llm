"use client";

import { useMemo, useState, type FormEvent } from "react";
import { Copy, Plus } from "lucide-react";
import { toast } from "sonner";
import { errorMessage } from "@/api/client";
import { useMe } from "@/api/queries/auth";
import {
  useCreateKey,
  useDeleteKey,
  useKeys,
  useRegenerateKey,
  useSetKeyBlocked,
  useUpdateKey,
  type ApiKey,
  type NewApiKey,
} from "@/api/queries/keys";
import { useTeams } from "@/api/queries/teams";
import { useUsers } from "@/api/queries/users";
import { NoAccess } from "@/components/no-access";
import { BudgetResetField } from "@/components/budget-reset-field";
import { GuardrailPicker } from "@/components/guardrail-picker";
import { SpendBudget } from "@/components/spend-budget";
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
import { Field, FieldDescription, FieldGroup, FieldLabel } from "@/components/ui/field";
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
import {
  formatDate,
  formatDateTime,
  formatModelBudgets,
  formatMoney,
  optionalNumber,
  parseModelBudgets,
  splitList,
} from "@/lib/format";
import { useCan, useCanAny } from "@/lib/permissions";

export default function KeysPage() {
  if (!useCanAny("keys:read:own", "keys:read:all")) return <NoAccess />;
  return <Keys />;
}

function keyStatus(key: ApiKey): "Active" | "Blocked" | "Expired" {
  if (key.blocked) return "Blocked";
  if (key.expires_at && new Date(key.expires_at) <= new Date()) return "Expired";
  return "Active";
}

/** When the old secret stops working, while a regenerate's grace period is running */
function oldSecretUntil(key: ApiKey): string | null {
  const until = key.previous_key_expires_at;
  return until && new Date(until) > new Date() ? until : null;
}

function Keys() {
  const { data: me } = useMe();
  const seesAll = useCan("keys:read:all");
  const canWriteAll = useCan("keys:write:all");
  const canWriteOwn = useCan("keys:write:own");
  const canCreate = useCanAny("keys:write:own", "keys:write:all");
  const { data: keys, isPending, isError, refetch } = useKeys();
  // Readable by anyone who can see keys; used to name owners/teams. Users need users:read.
  const { data: teams } = useTeams();
  const { data: users } = useUsers(useCan("users:read"));

  const teamName = useMemo(
    () => new Map((teams ?? []).map((t) => [t.id, t.name])),
    [teams],
  );
  const userName = useMemo(
    () => new Map((users ?? []).map((u) => [u.id, u.name])),
    [users],
  );

  const isTeamAdminOf = (teamId: number) =>
    !!me?.teams.some((t) => t.id === teamId && t.role === "team_admin");

  const canManage = (key: ApiKey) =>
    canWriteAll ||
    (canWriteOwn && key.user_id === me?.id) ||
    (key.team_id != null && isTeamAdminOf(key.team_id));

  function ownerLabel(key: ApiKey) {
    if (key.user_id == null) return key.team_id != null ? "Service account" : "—";
    if (key.user_id === me?.id) return "You";
    return userName.get(key.user_id) ?? `User #${key.user_id}`;
  }

  return (
    <div className="space-y-6">
      <div className="flex items-start justify-between gap-4">
        <div>
          <h1 className="text-2xl font-semibold">API keys</h1>
          <p className="text-sm text-muted-foreground">
            {seesAll ? "Everyone's keys." : "Your keys."} Send one as a Bearer token to the
            OpenAI-compatible API.
          </p>
        </div>
        {canCreate && <CreateKeyDialog />}
      </div>

      {isPending ? (
        <Skeleton className="h-32 w-full" />
      ) : isError ? (
        <p className="text-destructive">
          Failed to load keys.{" "}
          <Button variant="link" onClick={() => refetch()}>
            Retry
          </Button>
        </p>
      ) : keys.length === 0 ? (
        <p className="text-muted-foreground">No keys yet.</p>
      ) : (
        <Table>
          <TableHeader>
            <TableRow>
              <TableHead>Name</TableHead>
              <TableHead>Key</TableHead>
              <TableHead>Owner</TableHead>
              <TableHead>Models</TableHead>
              <TableHead>Spend</TableHead>
              <TableHead className="text-right">RPM / TPM</TableHead>
              <TableHead>Expires</TableHead>
              <TableHead>Status</TableHead>
              <TableHead className="w-0" />
            </TableRow>
          </TableHeader>
          <TableBody>
            {keys.map((key) => {
              const status = keyStatus(key);
              return (
                <TableRow key={key.id}>
                  <TableCell className="font-medium">{key.name}</TableCell>
                  <TableCell className="font-mono text-xs">
                    {key.key_prefix}…
                    {oldSecretUntil(key) && (
                      <div className="font-sans text-muted-foreground">
                        Old secret works until {formatDateTime(oldSecretUntil(key))}
                      </div>
                    )}
                  </TableCell>
                  <TableCell>
                    <div>{ownerLabel(key)}</div>
                    {key.team_id != null && (
                      <div className="text-xs text-muted-foreground">
                        {teamName.get(key.team_id) ?? `Team #${key.team_id}`}
                      </div>
                    )}
                  </TableCell>
                  <TableCell className="text-muted-foreground" title={key.models.join(", ")}>
                    {key.models.length ? `${key.models.length} allowed` : "All"}
                  </TableCell>
                  <TableCell>
                    <SpendBudget spend={key.spend} max={key.max_budget} resetAt={key.budget_reset_at} />
                    <ModelBudgets apiKey={key} />
                  </TableCell>
                  <TableCell className="text-right tabular-nums">
                    {(key.rpm_limit ?? "—") + " / " + (key.tpm_limit ?? "—")}
                    {key.max_parallel_requests != null && (
                      <div className="text-xs text-muted-foreground">
                        {key.max_parallel_requests} at once
                      </div>
                    )}
                  </TableCell>
                  <TableCell>{formatDate(key.expires_at, "Never")}</TableCell>
                  <TableCell>
                    <Badge
                      variant={
                        status === "Active"
                          ? "secondary"
                          : status === "Blocked"
                            ? "destructive"
                            : "outline"
                      }
                    >
                      {status}
                    </Badge>
                  </TableCell>
                  <TableCell className="flex justify-end gap-1">
                    {canManage(key) && (
                      <>
                        <EditKeyDialog apiKey={key} />
                        <RegenerateKeyDialog apiKey={key} />
                        <BlockKeyButton apiKey={key} />
                        <DeleteKeyButton apiKey={key} />
                      </>
                    )}
                  </TableCell>
                </TableRow>
              );
            })}
          </TableBody>
        </Table>
      )}
    </div>
  );
}

function CreateKeyDialog() {
  const { data: me } = useMe();
  const canWriteAll = useCan("keys:write:all");
  const { data: teams } = useTeams();
  const { data: users } = useUsers(canWriteAll);
  const create = useCreateKey();
  const fullKey = create.data?.key; // only ever in this response

  const [open, setOpen] = useState(false);
  const [name, setName] = useState("");
  const [teamId, setTeamId] = useState(0); // 0 = personal
  const [ownerId, setOwnerId] = useState<number | null>(null);
  const [serviceAccount, setServiceAccount] = useState(false);
  const [models, setModels] = useState("");
  const [budget, setBudget] = useState("");
  const [period, setPeriod] = useState("");
  const [rpm, setRpm] = useState("");
  const [tpm, setTpm] = useState("");
  const [days, setDays] = useState("");
  const [parallel, setParallel] = useState("");
  const [modelBudgets, setModelBudgets] = useState("");
  const [guardrails, setGuardrails] = useState<string[]>([]);

  const teamItems = [
    { value: 0, label: "Personal (no team)" },
    ...(teams ?? []).map((t) => ({ value: t.id, label: t.name })),
  ];
  const ownerItems = (users ?? []).map((u) => ({ value: u.id, label: `${u.name} · ${u.email}` }));

  function reset() {
    setName("");
    setTeamId(0);
    setOwnerId(null);
    setServiceAccount(false);
    setModels("");
    setBudget("");
    setPeriod("");
    setRpm("");
    setTpm("");
    setDays("");
    setParallel("");
    setModelBudgets("");
    setGuardrails([]);
    create.reset();
  }

  function onOpenChange(next: boolean) {
    setOpen(next);
    if (!next) reset();
  }

  function onSubmit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    const body: NewApiKey = { name: name.trim() };
    if (teamId > 0) body.team_id = teamId;
    if (serviceAccount && teamId > 0) {
      body.service_account = true;
    } else if (canWriteAll && ownerId && ownerId !== me?.id) {
      body.user_id = ownerId;
    }
    const m = splitList(models);
    if (m.length) body.models = m;
    const b = optionalNumber(budget);
    if (b != null) body.max_budget = b;
    if (period) body.budget_duration = period;
    const r = optionalNumber(rpm);
    if (r != null) body.rpm_limit = r;
    const t = optionalNumber(tpm);
    if (t != null) body.tpm_limit = t;
    const d = optionalNumber(days);
    if (d != null) body.expires_in_days = d;
    const p = optionalNumber(parallel);
    if (p != null) body.max_parallel_requests = p;
    const mb = parseModelBudgets(modelBudgets);
    if (!mb) {
      toast.error(MODEL_BUDGETS_HINT);
      return;
    }
    if (Object.keys(mb).length) body.model_max_budget = mb;
    if (guardrails.length) body.guardrails = guardrails;
    create.mutate(body);
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogTrigger render={<Button />}>
        <Plus />
        Create key
      </DialogTrigger>
      <DialogContent className="sm:max-w-lg">
        {fullKey ? (
          <NewKeySecret
            fullKey={fullKey}
            title="Copy your new key"
            note="Store it somewhere safe."
          />
        ) : (
          <form onSubmit={onSubmit}>
            <FieldGroup>
              <DialogHeader>
                <DialogTitle>Create API key</DialogTitle>
                <DialogDescription>Leave limits blank for no limit.</DialogDescription>
              </DialogHeader>
              <Field>
                <FieldLabel htmlFor="key-name">Name</FieldLabel>
                <Input
                  id="key-name"
                  placeholder="e.g. Support bot"
                  value={name}
                  onChange={(e) => setName(e.target.value)}
                  required
                />
              </Field>
              {teamItems.length > 1 && (
                <Field>
                  <FieldLabel htmlFor="key-team">Team</FieldLabel>
                  <Select
                    items={teamItems}
                    value={teamId}
                    onValueChange={(id) => {
                      if (id == null) return;
                      setTeamId(id as number);
                      if (id === 0) setServiceAccount(false);
                    }}
                  >
                    <SelectTrigger id="key-team">
                      <SelectValue />
                    </SelectTrigger>
                    <SelectContent>
                      {teamItems.map((t) => (
                        <SelectItem key={t.value} value={t.value}>
                          {t.label}
                        </SelectItem>
                      ))}
                    </SelectContent>
                  </Select>
                </Field>
              )}
              {canWriteAll && !serviceAccount && ownerItems.length > 0 && (
                <Field>
                  <FieldLabel htmlFor="key-owner">Owner</FieldLabel>
                  <Select
                    items={[{ value: 0, label: "Me" }, ...ownerItems]}
                    value={ownerId ?? 0}
                    onValueChange={(id) => setOwnerId(id === 0 ? null : (id as number))}
                  >
                    <SelectTrigger id="key-owner">
                      <SelectValue />
                    </SelectTrigger>
                    <SelectContent>
                      {[{ value: 0, label: "Me" }, ...ownerItems].map((u) => (
                        <SelectItem key={u.value} value={u.value}>
                          {u.label}
                        </SelectItem>
                      ))}
                    </SelectContent>
                  </Select>
                </Field>
              )}
              {teamId > 0 && (
                <label className="flex items-center gap-2 text-sm">
                  <input
                    type="checkbox"
                    checked={serviceAccount}
                    onChange={(e) => setServiceAccount(e.target.checked)}
                  />
                  Service-account key (belongs to the team, survives people leaving)
                </label>
              )}
              <Field>
                <FieldLabel htmlFor="key-models">Allowed models</FieldLabel>
                <Input
                  id="key-models"
                  className="font-mono"
                  placeholder="comma-separated; blank = whatever the team allows"
                  value={models}
                  onChange={(e) => setModels(e.target.value)}
                />
              </Field>
              <ModelBudgetsField id="key-model-budgets" value={modelBudgets} onChange={setModelBudgets} />
              {canWriteAll && (
                <GuardrailPicker value={guardrails} onChange={setGuardrails} note={KEY_GUARDRAILS_NOTE} />
              )}
              <div className="grid grid-cols-2 gap-3 sm:grid-cols-3">
                <Field>
                  <FieldLabel htmlFor="key-budget">Budget $</FieldLabel>
                  <Input
                    id="key-budget"
                    type="number"
                    step="any"
                    min="0"
                    placeholder="none"
                    value={budget}
                    onChange={(e) => setBudget(e.target.value)}
                  />
                </Field>
                <BudgetResetField id="key-reset" value={period} onChange={setPeriod} />
                <Field>
                  <FieldLabel htmlFor="key-rpm">RPM</FieldLabel>
                  <Input
                    id="key-rpm"
                    type="number"
                    min="0"
                    placeholder="none"
                    value={rpm}
                    onChange={(e) => setRpm(e.target.value)}
                  />
                </Field>
                <Field>
                  <FieldLabel htmlFor="key-tpm">TPM</FieldLabel>
                  <Input
                    id="key-tpm"
                    type="number"
                    min="0"
                    placeholder="none"
                    value={tpm}
                    onChange={(e) => setTpm(e.target.value)}
                  />
                </Field>
                <Field>
                  <FieldLabel htmlFor="key-days">Expires (days)</FieldLabel>
                  <Input
                    id="key-days"
                    type="number"
                    min="1"
                    max="3650"
                    placeholder="never"
                    value={days}
                    onChange={(e) => setDays(e.target.value)}
                  />
                </Field>
                <Field>
                  <FieldLabel htmlFor="key-parallel">Max at once</FieldLabel>
                  <Input
                    id="key-parallel"
                    type="number"
                    min="1"
                    placeholder="none"
                    value={parallel}
                    onChange={(e) => setParallel(e.target.value)}
                  />
                </Field>
              </div>
              {create.error && (
                <p role="alert" className="text-sm text-destructive">
                  {errorMessage(create.error)}
                </p>
              )}
              <DialogFooter>
                <Button type="submit" disabled={create.isPending}>
                  {create.isPending ? "Creating…" : "Create key"}
                </Button>
              </DialogFooter>
            </FieldGroup>
          </form>
        )}
      </DialogContent>
    </Dialog>
  );
}

// Only admins set a key's guardrails, so its owner can't remove them
const KEY_GUARDRAILS_NOTE = "Besides its team's. Only admins can change these.";

function EditKeyDialog({ apiKey }: { apiKey: ApiKey }) {
  const canWriteAll = useCan("keys:write:all");
  const [open, setOpen] = useState(false);
  const [name, setName] = useState(apiKey.name);
  const [models, setModels] = useState(apiKey.models.join(", "));
  const [budget, setBudget] = useState(apiKey.max_budget?.toString() ?? "");
  const [period, setPeriod] = useState(apiKey.budget_duration ?? "");
  const [rpm, setRpm] = useState(apiKey.rpm_limit?.toString() ?? "");
  const [tpm, setTpm] = useState(apiKey.tpm_limit?.toString() ?? "");
  const [parallel, setParallel] = useState(apiKey.max_parallel_requests?.toString() ?? "");
  const [modelBudgets, setModelBudgets] = useState(formatModelBudgets(apiKey.model_max_budget));
  const [guardrails, setGuardrails] = useState(apiKey.guardrails);
  const update = useUpdateKey();

  function onOpenChange(next: boolean) {
    setOpen(next);
    if (!next) {
      setName(apiKey.name);
      setModels(apiKey.models.join(", "));
      setBudget(apiKey.max_budget?.toString() ?? "");
      setPeriod(apiKey.budget_duration ?? "");
      setRpm(apiKey.rpm_limit?.toString() ?? "");
      setTpm(apiKey.tpm_limit?.toString() ?? "");
      setParallel(apiKey.max_parallel_requests?.toString() ?? "");
      setModelBudgets(formatModelBudgets(apiKey.model_max_budget));
      setGuardrails(apiKey.guardrails);
      update.reset();
    }
  }

  function onSubmit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    const mb = parseModelBudgets(modelBudgets);
    if (!mb) {
      toast.error(MODEL_BUDGETS_HINT);
      return;
    }
    update.mutate(
      {
        id: apiKey.id,
        name: name.trim(),
        models: splitList(models),
        max_budget: optionalNumber(budget),
        budget_duration: period,
        rpm_limit: optionalNumber(rpm),
        tpm_limit: optionalNumber(tpm),
        max_parallel_requests: optionalNumber(parallel),
        model_max_budget: mb,
        ...(canWriteAll && { guardrails }),
      },
      {
        onSuccess: () => {
          toast.success(`“${name.trim()}” saved`);
          onOpenChange(false);
        },
      },
    );
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogTrigger render={<Button variant="ghost" size="sm" />}>Edit</DialogTrigger>
      <DialogContent>
        <form onSubmit={onSubmit}>
          <FieldGroup>
            <DialogHeader>
              <DialogTitle>Edit “{apiKey.name}”</DialogTitle>
              <DialogDescription>Leave a limit blank for no limit.</DialogDescription>
            </DialogHeader>
            <Field>
              <FieldLabel htmlFor="edit-key-name">Name</FieldLabel>
              <Input
                id="edit-key-name"
                value={name}
                onChange={(e) => setName(e.target.value)}
                required
              />
            </Field>
            <Field>
              <FieldLabel htmlFor="edit-key-models">Allowed models</FieldLabel>
              <Input
                id="edit-key-models"
                className="font-mono"
                placeholder="comma-separated; blank = whatever the team allows"
                value={models}
                onChange={(e) => setModels(e.target.value)}
              />
            </Field>
            <ModelBudgetsField
              id="edit-key-model-budgets"
              value={modelBudgets}
              onChange={setModelBudgets}
            />
            {canWriteAll && (
              <GuardrailPicker value={guardrails} onChange={setGuardrails} note={KEY_GUARDRAILS_NOTE} />
            )}
            <div className="grid grid-cols-2 gap-3">
              <Field>
                <FieldLabel htmlFor="edit-key-budget">Budget $</FieldLabel>
                <Input
                  id="edit-key-budget"
                  type="number"
                  step="any"
                  min="0"
                  placeholder="none"
                  value={budget}
                  onChange={(e) => setBudget(e.target.value)}
                />
              </Field>
              <BudgetResetField id="edit-key-reset" value={period} onChange={setPeriod} />
              <Field>
                <FieldLabel htmlFor="edit-key-rpm">RPM</FieldLabel>
                <Input
                  id="edit-key-rpm"
                  type="number"
                  min="0"
                  placeholder="none"
                  value={rpm}
                  onChange={(e) => setRpm(e.target.value)}
                />
              </Field>
              <Field>
                <FieldLabel htmlFor="edit-key-tpm">TPM</FieldLabel>
                <Input
                  id="edit-key-tpm"
                  type="number"
                  min="0"
                  placeholder="none"
                  value={tpm}
                  onChange={(e) => setTpm(e.target.value)}
                />
              </Field>
              <Field>
                <FieldLabel htmlFor="edit-key-parallel">Max at once</FieldLabel>
                <Input
                  id="edit-key-parallel"
                  type="number"
                  min="1"
                  placeholder="none"
                  value={parallel}
                  onChange={(e) => setParallel(e.target.value)}
                />
              </Field>
            </div>
            {update.error && (
              <p role="alert" className="text-sm text-destructive">
                {errorMessage(update.error)}
              </p>
            )}
            <DialogFooter>
              <DialogClose render={<Button variant="outline" />}>Cancel</DialogClose>
              <Button type="submit" disabled={update.isPending}>
                {update.isPending ? "Saving…" : "Save"}
              </Button>
            </DialogFooter>
          </FieldGroup>
        </form>
      </DialogContent>
    </Dialog>
  );
}

function BlockKeyButton({ apiKey }: { apiKey: ApiKey }) {
  const setBlocked = useSetKeyBlocked();
  return (
    <Button
      variant="ghost"
      size="sm"
      disabled={setBlocked.isPending}
      onClick={() =>
        setBlocked.mutate(
          { id: apiKey.id, blocked: !apiKey.blocked },
          {
            onSuccess: () =>
              toast.success(`“${apiKey.name}” ${apiKey.blocked ? "unblocked" : "blocked"}`),
            onError: (error) => toast.error(errorMessage(error)),
          },
        )
      }
    >
      {apiKey.blocked ? "Unblock" : "Block"}
    </Button>
  );
}

function DeleteKeyButton({ apiKey }: { apiKey: ApiKey }) {
  const [open, setOpen] = useState(false);
  const del = useDeleteKey();

  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DialogTrigger render={<Button variant="ghost" size="sm" className="text-destructive" />}>
        Delete
      </DialogTrigger>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Delete “{apiKey.name}”?</DialogTitle>
          <DialogDescription>
            Anything using this key stops working immediately. This can&apos;t be undone — to pause
            it instead, block it.
          </DialogDescription>
        </DialogHeader>
        <DialogFooter>
          <DialogClose render={<Button variant="outline" />}>Cancel</DialogClose>
          <Button
            variant="destructive"
            disabled={del.isPending}
            onClick={() =>
              del.mutate(apiKey.id, {
                onSuccess: () => {
                  setOpen(false);
                  toast.success(`“${apiKey.name}” deleted`);
                },
                onError: (error) => toast.error(errorMessage(error)),
              })
            }
          >
            Delete key
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

/** The full key, shown once after create or regenerate: the server keeps only its hash. */
function NewKeySecret({ fullKey, title, note }: { fullKey: string; title: string; note: string }) {
  function copy() {
    navigator.clipboard.writeText(fullKey).then(
      () => toast.success("Key copied to clipboard"),
      () => toast.error("Couldn't copy. Select the key and copy it manually."),
    );
  }
  return (
    <>
      <DialogHeader>
        <DialogTitle>{title}</DialogTitle>
        <DialogDescription>This is the only time it&apos;s shown. {note}</DialogDescription>
      </DialogHeader>
      <div className="flex gap-2">
        <Input
          readOnly
          value={fullKey}
          aria-label="New API key"
          className="font-mono text-xs"
          onFocus={(e) => e.currentTarget.select()}
        />
        <Button variant="outline" size="icon" onClick={copy} aria-label="Copy key">
          <Copy />
        </Button>
      </div>
      <DialogFooter>
        <DialogClose render={<Button />}>Done</DialogClose>
      </DialogFooter>
    </>
  );
}

const graceItems = [
  { value: 0, label: "Immediately" },
  { value: 1, label: "In 1 hour" },
  { value: 24, label: "In 24 hours" },
  { value: 72, label: "In 3 days" },
];

function RegenerateKeyDialog({ apiKey }: { apiKey: ApiKey }) {
  const [open, setOpen] = useState(false);
  const [grace, setGrace] = useState(0);
  const regen = useRegenerateKey();
  const result = regen.data; // only ever in this response

  function onOpenChange(next: boolean) {
    setOpen(next);
    if (!next) {
      setGrace(0);
      regen.reset();
    }
  }

  const until = result?.api_key.previous_key_expires_at;
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogTrigger render={<Button variant="ghost" size="sm" />}>Regenerate</DialogTrigger>
      <DialogContent className="sm:max-w-lg">
        {result ? (
          <NewKeySecret
            fullKey={result.key}
            title="Copy the new secret"
            note={
              until
                ? `Put it wherever “${apiKey.name}” is used before ${formatDateTime(until)}, when the old secret stops working.`
                : `Put it wherever “${apiKey.name}” is used: the old secret no longer works.`
            }
          />
        ) : (
          <>
            <DialogHeader>
              <DialogTitle>Regenerate “{apiKey.name}”?</DialogTitle>
              <DialogDescription>
                It gets a new secret to use in place of the old one. Its budget, spend, limits
                and history stay as they are.
              </DialogDescription>
            </DialogHeader>
            <Field>
              <FieldLabel htmlFor={`grace-${apiKey.id}`}>Old secret stops working</FieldLabel>
              <Select
                items={graceItems}
                value={grace}
                onValueChange={(v) => setGrace((v as number | null) ?? 0)}
              >
                <SelectTrigger id={`grace-${apiKey.id}`}>
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {graceItems.map((g) => (
                    <SelectItem key={g.value} value={g.value}>
                      {g.label}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </Field>
            <DialogFooter>
              <DialogClose render={<Button variant="outline" />}>Cancel</DialogClose>
              <Button
                disabled={regen.isPending}
                onClick={() =>
                  regen.mutate(
                    { id: apiKey.id, grace_hours: grace },
                    { onError: (error) => toast.error(errorMessage(error)) },
                  )
                }
              >
                Regenerate key
              </Button>
            </DialogFooter>
          </>
        )}
      </DialogContent>
    </Dialog>
  );
}

const MODEL_BUDGETS_HINT = "Per-model budgets: use model=amount, e.g. openai/gpt-4o=5";

function ModelBudgetsField({
  id,
  value,
  onChange,
}: {
  id: string;
  value: string;
  onChange: (value: string) => void;
}) {
  return (
    <Field>
      <FieldLabel htmlFor={id}>Per-model budgets $</FieldLabel>
      <Input
        id={id}
        className="font-mono"
        placeholder="openai/gpt-4o=5, anthropic/claude-sonnet=20"
        value={value}
        onChange={(e) => onChange(e.target.value)}
      />
      <FieldDescription>
        Caps on top of the key&apos;s budget, reset with it. Blank = none.
      </FieldDescription>
    </Field>
  );
}

/** Each per-model budget under the key's own, with what that model has spent */
function ModelBudgets({ apiKey }: { apiKey: ApiKey }) {
  const budgets = Object.entries(apiKey.model_max_budget);
  if (budgets.length === 0) return null;
  return (
    <ul className="mt-1 space-y-0.5 text-xs text-muted-foreground">
      {budgets.map(([model, max]) => {
        const spent = apiKey.model_spend[model] ?? 0;
        return (
          <li key={model} className={spent >= max ? "text-destructive" : undefined}>
            {model}: {formatMoney(spent)} of {formatMoney(max)}
            {spent >= max && " · used up"}
          </li>
        );
      })}
    </ul>
  );
}
