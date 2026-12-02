"use client";

import { useState, type FormEvent } from "react";
import { Copy, Plus } from "lucide-react";
import { toast } from "sonner";
import { errorMessage } from "@/api/client";
import { useMe } from "@/api/queries/auth";
import { useCreateKey, useKeys, useRevokeKey, type ApiKey } from "@/api/queries/keys";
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
import { Skeleton } from "@/components/ui/skeleton";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import { Can, useCan, useCanAny } from "@/lib/permissions";

export default function KeysPage() {
  if (!useCanAny("keys:read:own", "keys:read:all")) return <NoAccess />;
  return <Keys />;
}

function formatDate(iso: string | null | undefined) {
  return iso
    ? new Date(iso).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" })
    : "Never";
}

function status(key: ApiKey) {
  if (key.revoked_at) return "Revoked";
  if (key.expires_at && new Date(key.expires_at) <= new Date()) return "Expired";
  return "Active";
}

function Keys() {
  const { data: me } = useMe();
  const seesAll = useCan("keys:read:all");
  const canWriteOwn = useCan("keys:write:own");
  const canWriteAll = useCan("keys:write:all");
  const { data: keys, isPending, isError, refetch } = useKeys();

  const canRevoke = (key: ApiKey) =>
    canWriteAll || (canWriteOwn && key.user_id === me?.id);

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
        <Can permission="keys:write:own">
          <CreateKeyDialog />
        </Can>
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
              {seesAll && <TableHead>Owner</TableHead>}
              <TableHead>Created</TableHead>
              <TableHead>Last used</TableHead>
              <TableHead>Status</TableHead>
              <TableHead className="w-0" />
            </TableRow>
          </TableHeader>
          <TableBody>
            {keys.map((key) => (
              <TableRow key={key.id}>
                <TableCell className="font-medium">{key.name}</TableCell>
                <TableCell className="font-mono text-xs">{key.key_prefix}…</TableCell>
                {seesAll && <TableCell>{key.owner_email}</TableCell>}
                <TableCell>{formatDate(key.created_at)}</TableCell>
                <TableCell>{formatDate(key.last_used_at)}</TableCell>
                <TableCell>
                  <Badge variant={status(key) === "Active" ? "secondary" : "outline"}>
                    {status(key)}
                  </Badge>
                </TableCell>
                <TableCell>
                  {!key.revoked_at && canRevoke(key) && <RevokeKeyButton apiKey={key} />}
                </TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      )}
    </div>
  );
}

function CreateKeyDialog() {
  const [open, setOpen] = useState(false);
  const [name, setName] = useState("");
  const create = useCreateKey();
  const fullKey = create.data?.key; // only ever in this response

  function onOpenChange(next: boolean) {
    setOpen(next);
    if (!next) {
      // Forget the key as soon as the dialog closes
      setName("");
      create.reset();
    }
  }

  function onSubmit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    create.mutate(name.trim());
  }

  function copy() {
    if (!fullKey) return;
    navigator.clipboard.writeText(fullKey).then(
      () => toast.success("Key copied to clipboard"),
      () => toast.error("Couldn't copy. Select the key and copy it manually."),
    );
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogTrigger render={<Button />}>
        <Plus />
        Create key
      </DialogTrigger>
      <DialogContent>
        {fullKey ? (
          <>
            <DialogHeader>
              <DialogTitle>Copy your new key</DialogTitle>
              <DialogDescription>
                This is the only time it&apos;s shown. Store it somewhere safe.
              </DialogDescription>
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
        ) : (
          <form onSubmit={onSubmit}>
            <FieldGroup>
              <DialogHeader>
                <DialogTitle>Create API key</DialogTitle>
                <DialogDescription>Name it after what will use it.</DialogDescription>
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

function RevokeKeyButton({ apiKey }: { apiKey: ApiKey }) {
  const [open, setOpen] = useState(false);
  const revoke = useRevokeKey();

  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DialogTrigger render={<Button variant="ghost" size="sm" className="text-destructive" />}>
        Revoke
      </DialogTrigger>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Revoke “{apiKey.name}”?</DialogTitle>
          <DialogDescription>
            Anything using this key stops working immediately. This can&apos;t be undone.
          </DialogDescription>
        </DialogHeader>
        <DialogFooter>
          <DialogClose render={<Button variant="outline" />}>Cancel</DialogClose>
          <Button
            variant="destructive"
            disabled={revoke.isPending}
            onClick={() =>
              revoke.mutate(apiKey.id, {
                onSuccess: () => {
                  setOpen(false);
                  toast.success(`“${apiKey.name}” revoked`);
                },
                onError: (error) => toast.error(errorMessage(error)),
              })
            }
          >
            Revoke key
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
