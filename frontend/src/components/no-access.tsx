import { ShieldX } from "lucide-react";

export function NoAccess() {
  return (
    <div className="flex flex-col items-center gap-2 py-24 text-center">
      <ShieldX className="size-10 text-muted-foreground" />
      <h1 className="text-lg font-semibold">You don&apos;t have access to this page</h1>
      <p className="text-sm text-muted-foreground">
        Ask an administrator if you need it.
      </p>
    </div>
  );
}
