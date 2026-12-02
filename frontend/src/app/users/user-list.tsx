"use client";

import { useUsers } from "@/api/queries/users";

export default function UserList() {
  const { data: users, isPending, isError, refetch, isFetching } = useUsers();

  if (isPending) return <p className="text-zinc-500">Loading users…</p>;

  if (isError)
    return (
      <p className="text-red-600">
        Failed to load users.{" "}
        <button className="underline" onClick={() => refetch()}>
          Retry
        </button>
      </p>
    );

  if (users.length === 0) return <p className="text-zinc-500">No users yet.</p>;

  return (
    <ul className={`divide-y ${isFetching ? "opacity-60" : ""}`}>
      {users.map((u) => (
        <li key={u.id} className="py-2">
          {u.name} — {u.email}
        </li>
      ))}
    </ul>
  );
}
