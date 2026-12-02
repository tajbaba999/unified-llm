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
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Dialog,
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

export default function UsersPage() {
  if (!useCan("users:read")) return <NoAccess />;
  return <Users />;
}

// Display names only; what each role may do comes from the server
const roleLabels: Record<Role, string> = { admin: "Admin", member: "Member", viewer: "Viewer" };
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
    <Select items={roleItems} value={value} onValueChange={(role) => role && onChange(role)}>
      <SelectTrigger id={id} size="sm" className="w-28">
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
              <TableHead>Status</TableHead>
              {canWrite && <TableHead className="w-0" />}
            </TableRow>
          </TableHeader>
          <TableBody>
            {users.map((user) => {
              // Your own row is read-only: you can't demote or deactivate yourself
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
                    <Badge variant={user.is_active ? "secondary" : "outline"}>
                      {user.is_active ? "Active" : "Deactivated"}
                    </Badge>
                  </TableCell>
                  {canWrite && (
                    <TableCell>
                      {editable && (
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

const emptyUser: NewUser = { name: "", email: "", password: "", role: "member" };

function CreateUserDialog() {
  const [open, setOpen] = useState(false);
  const [form, setForm] = useState<NewUser>(emptyUser);
  const create = useCreateUser();

  const set = (field: "name" | "email" | "password") => (e: ChangeEvent<HTMLInputElement>) =>
    setForm((f) => ({ ...f, [field]: e.target.value }));

  function onOpenChange(next: boolean) {
    setOpen(next);
    if (!next) {
      setForm(emptyUser);
      create.reset();
    }
  }

  function onSubmit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    create.mutate(form, {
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
            <Field>
              <FieldLabel htmlFor="user-role">Role</FieldLabel>
              <RoleSelect
                id="user-role"
                value={form.role}
                onChange={(role) => setForm((f) => ({ ...f, role }))}
              />
            </Field>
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
