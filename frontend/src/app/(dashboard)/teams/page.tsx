"use client";

import { useMemo, useState, type FormEvent } from "react";
import { Plus, UserPlus, X } from "lucide-react";
import { toast } from "sonner";
import { errorMessage } from "@/api/client";
import { useMe } from "@/api/queries/auth";
import {
  useAddMember,
  useCreateTeam,
  useRemoveMember,
  useTeamMembers,
  useTeams,
  useUpdateTeam,
  type NewTeam,
  type Team,
  type TeamRole,
} from "@/api/queries/teams";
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
import { optionalNumber, splitList } from "@/lib/format";
import { Can, useCan } from "@/lib/permissions";

const teamRoleLabels: Record<TeamRole, string> = { team_admin: "Team admin", member: "Member" };
const teamRoleItems = (Object.keys(teamRoleLabels) as TeamRole[]).map((value) => ({
  value,
  label: teamRoleLabels[value],
}));

export default function TeamsPage() {
  const { data: me } = useMe();
  const canRead = useCan("teams:read");
  // Team admins (and ordinary members) see their own teams even without teams:read.
  if (!canRead && !(me && me.teams.length > 0)) return <NoAccess />;
  return <Teams />;
}

function Teams() {
  const { data: me } = useMe();
  const canWrite = useCan("teams:write");
  const { data: teams, isPending, isError, refetch } = useTeams();
  const update = useUpdateTeam();

  const isTeamAdmin = (team: Team) =>
    !!me?.teams.some((t) => t.id === team.id && t.role === "team_admin");

  function toggleBlock(team: Team) {
    update.mutate(
      { id: team.id, blocked: !team.blocked },
      {
        onSuccess: () => toast.success(`${team.name} ${team.blocked ? "unblocked" : "blocked"}`),
        onError: (error) => toast.error(errorMessage(error)),
      },
    );
  }

  return (
    <div className="space-y-6">
      <div className="flex items-start justify-between gap-4">
        <div>
          <h1 className="text-2xl font-semibold">Teams</h1>
          <p className="text-sm text-muted-foreground">
            Group people, cap spend and limit which models they can reach.
          </p>
        </div>
        <Can permission="teams:write">
          <TeamDialog />
        </Can>
      </div>

      {isPending ? (
        <Skeleton className="h-32 w-full" />
      ) : isError ? (
        <p className="text-destructive">
          Failed to load teams.{" "}
          <Button variant="link" onClick={() => refetch()}>
            Retry
          </Button>
        </p>
      ) : teams.length === 0 ? (
        <p className="text-muted-foreground">No teams yet.</p>
      ) : (
        <Table>
          <TableHeader>
            <TableRow>
              <TableHead>Name</TableHead>
              <TableHead>Models</TableHead>
              <TableHead>Spend</TableHead>
              <TableHead className="text-right">RPM</TableHead>
              <TableHead className="text-right">TPM</TableHead>
              <TableHead>Status</TableHead>
              <TableHead className="w-0" />
            </TableRow>
          </TableHeader>
          <TableBody>
            {teams.map((team) => {
              const canManage = canWrite || isTeamAdmin(team);
              return (
                <TableRow key={team.id}>
                  <TableCell className="font-medium">{team.name}</TableCell>
                  <TableCell className="text-muted-foreground" title={team.models.join(", ")}>
                    {team.models.length ? `${team.models.length} allowed` : "All models"}
                  </TableCell>
                  <TableCell>
                    <SpendBudget spend={team.spend} max={team.max_budget} resetAt={team.budget_reset_at} />
                  </TableCell>
                  <TableCell className="text-right tabular-nums">{team.rpm_limit ?? "—"}</TableCell>
                  <TableCell className="text-right tabular-nums">{team.tpm_limit ?? "—"}</TableCell>
                  <TableCell>
                    <Badge variant={team.blocked ? "destructive" : "secondary"}>
                      {team.blocked ? "Blocked" : "Active"}
                    </Badge>
                  </TableCell>
                  <TableCell className="flex justify-end gap-1">
                    {canManage && <MembersDialog team={team} />}
                    {canWrite && (
                      <>
                        <TeamDialog team={team} />
                        <Button
                          variant="ghost"
                          size="sm"
                          disabled={update.isPending}
                          onClick={() => toggleBlock(team)}
                        >
                          {team.blocked ? "Unblock" : "Block"}
                        </Button>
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

function TeamDialog({ team }: { team?: Team }) {
  const editing = !!team;
  const [open, setOpen] = useState(false);
  const [name, setName] = useState(team?.name ?? "");
  const [models, setModels] = useState((team?.models ?? []).join(", "));
  const [budget, setBudget] = useState(team?.max_budget?.toString() ?? "");
  const [period, setPeriod] = useState(team?.budget_duration ?? "");
  const [rpm, setRpm] = useState(team?.rpm_limit?.toString() ?? "");
  const [tpm, setTpm] = useState(team?.tpm_limit?.toString() ?? "");
  const [guardrails, setGuardrails] = useState(team?.guardrails ?? []);
  const create = useCreateTeam();
  const update = useUpdateTeam();
  const pending = create.isPending || update.isPending;
  const error = create.error ?? update.error;

  function onOpenChange(next: boolean) {
    setOpen(next);
    if (!next) {
      setName(team?.name ?? "");
      setModels((team?.models ?? []).join(", "));
      setBudget(team?.max_budget?.toString() ?? "");
      setPeriod(team?.budget_duration ?? "");
      setRpm(team?.rpm_limit?.toString() ?? "");
      setTpm(team?.tpm_limit?.toString() ?? "");
      setGuardrails(team?.guardrails ?? []);
      create.reset();
      update.reset();
    }
  }

  function onSubmit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    const body: NewTeam = {
      name: name.trim(),
      models: splitList(models),
      max_budget: optionalNumber(budget),
      budget_duration: period,
      rpm_limit: optionalNumber(rpm),
      tpm_limit: optionalNumber(tpm),
      guardrails,
    };
    const done = () => {
      toast.success(`${body.name} saved`);
      onOpenChange(false);
    };
    if (editing) {
      update.mutate({ id: team.id, ...body }, { onSuccess: done });
    } else {
      create.mutate(body, { onSuccess: done });
    }
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogTrigger render={editing ? <Button variant="ghost" size="sm" /> : <Button />}>
        {editing ? "Edit" : <><Plus />Create team</>}
      </DialogTrigger>
      <DialogContent>
        <form onSubmit={onSubmit}>
          <FieldGroup>
            <DialogHeader>
              <DialogTitle>{editing ? "Edit team" : "Create team"}</DialogTitle>
              <DialogDescription>Leave a limit blank for no limit.</DialogDescription>
            </DialogHeader>
            <Field>
              <FieldLabel htmlFor="team-name">Name</FieldLabel>
              <Input
                id="team-name"
                value={name}
                onChange={(e) => setName(e.target.value)}
                required
              />
            </Field>
            <Field>
              <FieldLabel htmlFor="team-models">Allowed models</FieldLabel>
              <Input
                id="team-models"
                className="font-mono"
                placeholder="comma-separated; blank = every model"
                value={models}
                onChange={(e) => setModels(e.target.value)}
              />
            </Field>
            <GuardrailPicker
              value={guardrails}
              onChange={setGuardrails}
              note="For every request from the team's keys."
            />
            <div className="grid grid-cols-2 gap-3">
              <Field>
                <FieldLabel htmlFor="team-budget">Max budget $</FieldLabel>
                <Input
                  id="team-budget"
                  type="number"
                  step="any"
                  min="0"
                  placeholder="none"
                  value={budget}
                  onChange={(e) => setBudget(e.target.value)}
                />
              </Field>
              <BudgetResetField id="team-reset" value={period} onChange={setPeriod} />
              <Field>
                <FieldLabel htmlFor="team-rpm">RPM</FieldLabel>
                <Input
                  id="team-rpm"
                  type="number"
                  min="0"
                  placeholder="none"
                  value={rpm}
                  onChange={(e) => setRpm(e.target.value)}
                />
              </Field>
              <Field>
                <FieldLabel htmlFor="team-tpm">TPM</FieldLabel>
                <Input
                  id="team-tpm"
                  type="number"
                  min="0"
                  placeholder="none"
                  value={tpm}
                  onChange={(e) => setTpm(e.target.value)}
                />
              </Field>
            </div>
            {error && (
              <p role="alert" className="text-sm text-destructive">
                {errorMessage(error, "A team with that name already exists.")}
              </p>
            )}
            <DialogFooter>
              <DialogClose render={<Button variant="outline" />}>Cancel</DialogClose>
              <Button type="submit" disabled={pending}>
                {pending ? "Saving…" : editing ? "Save" : "Create team"}
              </Button>
            </DialogFooter>
          </FieldGroup>
        </form>
      </DialogContent>
    </Dialog>
  );
}

function MembersDialog({ team }: { team: Team }) {
  const [open, setOpen] = useState(false);
  const canReadUsers = useCan("users:read");
  const { data: members, isPending } = useTeamMembers(team.id, open);
  const { data: users } = useUsers(open && canReadUsers);
  const add = useAddMember(team.id);
  const remove = useRemoveMember(team.id);

  const [userId, setUserId] = useState<number | null>(null);
  const [role, setRole] = useState<TeamRole>("member");

  // Only offer people who aren't on the team yet.
  const addable = useMemo(() => {
    const onTeam = new Set((members ?? []).map((m) => m.user_id));
    return (users ?? []).filter((u) => !onTeam.has(u.id));
  }, [users, members]);
  const userItems = addable.map((u) => ({ value: u.id, label: `${u.name} · ${u.email}` }));

  function submitAdd(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    if (userId == null) return;
    add.mutate(
      { user_id: userId, role },
      {
        onSuccess: () => {
          toast.success("Member added");
          setUserId(null);
          setRole("member");
        },
        onError: (error) => toast.error(errorMessage(error)),
      },
    );
  }

  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DialogTrigger render={<Button variant="ghost" size="sm" />}>Members</DialogTrigger>
      <DialogContent className="sm:max-w-lg">
        <DialogHeader>
          <DialogTitle>{team.name} · members</DialogTitle>
          <DialogDescription>
            Team admins manage this team&apos;s members and keys. Changing a role takes effect on
            their next request.
          </DialogDescription>
        </DialogHeader>

        {isPending ? (
          <Skeleton className="h-24 w-full" />
        ) : members && members.length > 0 ? (
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>Name</TableHead>
                <TableHead>Role</TableHead>
                <TableHead>Spend</TableHead>
                <TableHead className="w-0" />
              </TableRow>
            </TableHeader>
            <TableBody>
              {members.map((m) => (
                <TableRow key={m.user_id}>
                  <TableCell>
                    <div className="font-medium">{m.name}</div>
                    <div className="text-xs text-muted-foreground">{m.email}</div>
                  </TableCell>
                  <TableCell>
                    <Select
                      items={teamRoleItems}
                      value={m.role}
                      onValueChange={(r) =>
                        r &&
                        r !== m.role &&
                        add.mutate(
                          { user_id: m.user_id, role: r as TeamRole },
                          {
                            onSuccess: () => toast.success(`${m.name} is now ${teamRoleLabels[r as TeamRole]}`),
                            onError: (error) => toast.error(errorMessage(error)),
                          },
                        )
                      }
                    >
                      <SelectTrigger size="sm" className="w-32">
                        <SelectValue />
                      </SelectTrigger>
                      <SelectContent>
                        {teamRoleItems.map((r) => (
                          <SelectItem key={r.value} value={r.value}>
                            {r.label}
                          </SelectItem>
                        ))}
                      </SelectContent>
                    </Select>
                  </TableCell>
                  <TableCell>
                    <SpendBudget spend={m.spend} max={m.max_budget} resetAt={m.budget_reset_at} />
                  </TableCell>
                  <TableCell>
                    <Button
                      variant="ghost"
                      size="icon"
                      aria-label={`Remove ${m.name}`}
                      disabled={remove.isPending}
                      onClick={() =>
                        remove.mutate(m.user_id, {
                          onSuccess: () => toast.success(`${m.name} removed`),
                          onError: (error) => toast.error(errorMessage(error)),
                        })
                      }
                    >
                      <X />
                    </Button>
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        ) : (
          <p className="text-sm text-muted-foreground">No members yet.</p>
        )}

        <form onSubmit={submitAdd} className="flex items-end gap-2 border-t pt-4">
          <Field className="flex-1">
            <FieldLabel htmlFor="add-member">Add member</FieldLabel>
            {canReadUsers ? (
              <Select
                items={userItems}
                value={userId ?? undefined}
                onValueChange={(id) => id != null && setUserId(id as number)}
              >
                <SelectTrigger id="add-member">
                  <SelectValue placeholder="Pick a user" />
                </SelectTrigger>
                <SelectContent>
                  {userItems.map((u) => (
                    <SelectItem key={u.value} value={u.value}>
                      {u.label}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            ) : (
              // No users:read — fall back to adding by user id.
              <Input
                id="add-member"
                type="number"
                min="1"
                placeholder="User id"
                value={userId ?? ""}
                onChange={(e) => setUserId(optionalNumber(e.target.value))}
              />
            )}
          </Field>
          <Select
            items={teamRoleItems}
            value={role}
            onValueChange={(r) => r && setRole(r as TeamRole)}
          >
            <SelectTrigger className="w-32">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {teamRoleItems.map((r) => (
                <SelectItem key={r.value} value={r.value}>
                  {r.label}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
          <Button type="submit" disabled={add.isPending || userId == null}>
            <UserPlus />
            Add
          </Button>
        </form>
      </DialogContent>
    </Dialog>
  );
}
