"use client";

import { useState, type ChangeEvent, type FormEvent } from "react";
import { Plus } from "lucide-react";
import { toast } from "sonner";
import { errorMessage } from "@/api/client";
import { useMe, type Role } from "@/api/queries/auth";
import {
  useCreateUser,
  useUpdateUser,
  useUsers,
  type NewUser,
  type UpdateUser,
  type User,
} from "@/api/queries/users";
import { NoAccess } from "@/components/no-access";
import { BudgetResetField } from "@/components/budget-reset-field";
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
import { optionalNumber } from "@/lib/format";
import { Can, roleLabels, useCan } from "@/lib/permissions";

export default function UsersPage() {
  if (!useCan("users:read")) return <NoAccess />;
  return <Users />;
}

const roleItems = (Object.keys(roleLabels) as Role[]).map((value) => ({
  value,
  label: roleLabels[value],
}));

function RoleSelect({
  value,
  onChange,
  id,
}: {
  value: Role;
  onChange: (role: Role) => void;
  id?: string;
}) {
  return (
    <Select items={roleItems} value={value} onValueChange={(role) => role && onChange(role as Role)}>
      <SelectTrigger id={id} size="sm" className="w-40">
        <SelectValue />
      </SelectTrigger>
      <SelectContent>
        {roleItems.map((r) => (
          <SelectItem key={r.value} value={r.value}>
            {r.label}
          </SelectItem>
        ))}
      </SelectContent>
    </Select>
  );
}

function Users() {
  const { data: me } = useMe();
  const canWrite = useCan("users:write");
  const { data: users, isPending, isError, refetch } = useUsers();
  const update = useUpdateUser();

  function change(user: User, body: UpdateUser, done: string) {
    update.mutate(
      { id: user.id, ...body },
      {
        onSuccess: () => toast.success(done),
        onError: (error) => toast.error(errorMessage(error)),
      },
    );
  }

  return (
    <div className="space-y-6">
      <div className="flex items-start justify-between gap-4">
        <div>
          <h1 className="text-2xl font-semibold">Users</h1>
          <p className="text-sm text-muted-foreground">
            Changing a role or deactivating someone signs them out everywhere.
          </p>
        </div>
        <Can permission="users:write">
          <CreateUserDialog />
        </Can>
      </div>

      {isPending ? (
        <Skeleton className="h-32 w-full" />
      ) : isError ? (
        <p className="text-destructive">
          Failed to load users.{" "}
          <Button variant="link" onClick={() => refetch()}>
            Retry
          </Button>
        </p>
      ) : (
        <Table>
          <TableHeader>
            <TableRow>
              <TableHead>Name</TableHead>
              <TableHead>Email</TableHead>
              <TableHead>Role</TableHead>
              <TableHead>Spend</TableHead>
              <TableHead>Status</TableHead>
              {canWrite && <TableHead className="w-0" />}
            </TableRow>
          </TableHeader>
          <TableBody>
            {users.map((user) => {
              // Your own row is read-only: you can't demote or deactivate yourself.
              const editable = canWrite && user.id !== me?.id;
              return (
                <TableRow key={user.id}>
                  <TableCell className="font-medium">
                    {user.name}
                    {user.id === me?.id && <span className="text-muted-foreground"> (you)</span>}
                  </TableCell>
                  <TableCell>{user.email}</TableCell>
                  <TableCell>
                    {editable ? (
                      <RoleSelect
                        value={user.role}
                        onChange={(role) =>
                          change(
                            user,
                            { role },
                            `${user.name} is now ${roleLabels[role]}. They'll need to sign in again.`,
                          )
                        }
                      />
                    ) : (
                      <Badge variant="secondary">{roleLabels[user.role]}</Badge>
                    )}
                  </TableCell>
                  <TableCell>
                    <SpendBudget spend={user.spend} max={user.max_budget} resetAt={user.budget_reset_at} />
                  </TableCell>
                  <TableCell>
                    <Badge variant={user.is_active ? "secondary" : "outline"}>
                      {user.is_active ? "Active" : "Deactivated"}
                    </Badge>
                  </TableCell>
                  {canWrite && (
                    <TableCell className="flex justify-end gap-1">
                      {editable && (
                        <>
                          <EditUserDialog user={user} />
                          <Button
                            variant="ghost"
                            size="sm"
                            disabled={update.isPending}
                            onClick={() =>
                              change(
                                user,
                                { is_active: !user.is_active },
                                user.is_active
                                  ? `${user.name} was deactivated and signed out.`
                                  : `${user.name} can sign in again.`,
                              )
                            }
                          >
                            {user.is_active ? "Deactivate" : "Activate"}
                          </Button>
                        </>
                      )}
                    </TableCell>
                  )}
                </TableRow>
              );
            })}
          </TableBody>
        </Table>
      )}
    </div>
  );
}

const emptyUser = { name: "", email: "", password: "", role: "internal_user" as Role };

function CreateUserDialog() {
  const [open, setOpen] = useState(false);
  const [form, setForm] = useState(emptyUser);
  const [budget, setBudget] = useState("");
  const [period, setPeriod] = useState("");
  const create = useCreateUser();

  const set = (field: "name" | "email" | "password") => (e: ChangeEvent<HTMLInputElement>) =>
    setForm((f) => ({ ...f, [field]: e.target.value }));

  function onOpenChange(next: boolean) {
    setOpen(next);
    if (!next) {
      setForm(emptyUser);
      setBudget("");
      setPeriod("");
      create.reset();
    }
  }

  function onSubmit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    const body: NewUser = {
      ...form,
      max_budget: optionalNumber(budget),
      budget_duration: period,
    };
    create.mutate(body, {
      onSuccess: (user) => {
        toast.success(`${user.name} can now sign in`);
        onOpenChange(false);
      },
    });
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogTrigger render={<Button />}>
        <Plus />
        Create user
      </DialogTrigger>
      <DialogContent>
        <form onSubmit={onSubmit}>
          <FieldGroup>
            <DialogHeader>
              <DialogTitle>Create user</DialogTitle>
              <DialogDescription>Share the password with them securely.</DialogDescription>
            </DialogHeader>
            <Field>
              <FieldLabel htmlFor="user-name">Name</FieldLabel>
              <Input id="user-name" value={form.name} onChange={set("name")} required />
            </Field>
            <Field>
              <FieldLabel htmlFor="user-email">Email</FieldLabel>
              <Input
                id="user-email"
                type="email"
                placeholder="jane@company.com"
                value={form.email}
                onChange={set("email")}
                required
              />
            </Field>
            <Field>
              <FieldLabel htmlFor="user-password">Password</FieldLabel>
              <Input
                id="user-password"
                type="password"
                autoComplete="new-password"
                minLength={12}
                placeholder="At least 12 characters"
                value={form.password}
                onChange={set("password")}
                required
              />
            </Field>
            <div className="grid grid-cols-2 gap-4">
              <Field>
                <FieldLabel htmlFor="user-role">Role</FieldLabel>
                <RoleSelect
                  id="user-role"
                  value={form.role}
                  onChange={(role) => setForm((f) => ({ ...f, role }))}
                />
              </Field>
              <Field>
                <FieldLabel htmlFor="user-budget">Max budget $</FieldLabel>
                <Input
                  id="user-budget"
                  type="number"
                  step="any"
                  min="0"
                  placeholder="none"
                  value={budget}
                  onChange={(e) => setBudget(e.target.value)}
                />
              </Field>
              <BudgetResetField id="user-reset" value={period} onChange={setPeriod} />
            </div>
            {create.error && (
              <p role="alert" className="text-sm text-destructive">
                {errorMessage(create.error, "A user with this email already exists.")}
              </p>
            )}
            <DialogFooter>
              <Button type="submit" disabled={create.isPending}>
                {create.isPending ? "Creating…" : "Create user"}
              </Button>
            </DialogFooter>
          </FieldGroup>
        </form>
      </DialogContent>
    </Dialog>
  );
}

function EditUserDialog({ user }: { user: User }) {
  const [open, setOpen] = useState(false);
  const [name, setName] = useState(user.name);
  const [budget, setBudget] = useState(user.max_budget?.toString() ?? "");
  const [period, setPeriod] = useState(user.budget_duration ?? "");
  const update = useUpdateUser();

  function onOpenChange(next: boolean) {
    setOpen(next);
    if (!next) {
      setName(user.name);
      setBudget(user.max_budget?.toString() ?? "");
      setPeriod(user.budget_duration ?? "");
      update.reset();
    }
  }

  function onSubmit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    update.mutate(
      {
        id: user.id,
        name: name.trim(),
        max_budget: optionalNumber(budget),
        budget_duration: period,
      },
      {
        onSuccess: () => {
          toast.success(`${name.trim()} saved`);
          onOpenChange(false);
        },
        onError: (error) => toast.error(errorMessage(error)),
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
              <DialogTitle>Edit {user.name}</DialogTitle>
              <DialogDescription>Leave the budget blank for no limit.</DialogDescription>
            </DialogHeader>
            <Field>
              <FieldLabel htmlFor="edit-user-name">Name</FieldLabel>
              <Input
                id="edit-user-name"
                value={name}
                onChange={(e) => setName(e.target.value)}
                required
              />
            </Field>
            <div className="grid grid-cols-2 gap-4">
              <Field>
                <FieldLabel htmlFor="edit-user-budget">Max budget $</FieldLabel>
                <Input
                  id="edit-user-budget"
                  type="number"
                  step="any"
                  min="0"
                  placeholder="none"
                  value={budget}
                  onChange={(e) => setBudget(e.target.value)}
                />
              </Field>
              <BudgetResetField id="edit-user-reset" value={period} onChange={setPeriod} />
            </div>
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
