import { Suspense } from "react";
import { connection } from "next/server";
import { api } from "@/api/client";
import CreateUserForm from "./create-user-form";

export default function UsersPage() {
  return (
    <main className="mx-auto w-full max-w-xl space-y-6 p-8">
      <h1 className="text-2xl font-semibold">Users</h1>
      <CreateUserForm />
      <Suspense fallback={<p className="text-zinc-500">Loading users…</p>}>
        <UserList />
      </Suspense>
    </main>
  );
}

async function UserList() {
  await connection(); // fetch per request, never during `next build`
  const users = await api
    .GET("/api/v1/users")
    .then((res) => res.data)
    .catch(() => undefined);

  if (!users) return <p className="text-red-600">Failed to load users</p>;
  if (users.length === 0) return <p className="text-zinc-500">No users yet.</p>;

  return (
    <ul className="divide-y">
      {users.map((u) => (
        <li key={u.id} className="py-2">
          {u.name} — {u.email}
        </li>
      ))}
    </ul>
  );
}
