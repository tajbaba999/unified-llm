"use client";

import { useState, type FormEvent } from "react";
import { ApiError } from "@/api/client";
import { useCreateUser } from "@/api/queries/users";

export default function CreateUserForm() {
  const [name, setName] = useState("");
  const [email, setEmail] = useState("");
  const createUser = useCreateUser();

  function onSubmit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    createUser.mutate(
      { name, email },
      {
        onSuccess: () => {
          setName("");
          setEmail("");
        },
      },
    );
  }

  const errorMessage =
    createUser.error instanceof ApiError && createUser.error.status === 409
      ? "Email already exists"
      : createUser.error
        ? "Something went wrong"
        : null;

  return (
    <form onSubmit={onSubmit} className="flex flex-wrap gap-2">
      <input
        className="border px-2 py-1"
        placeholder="Name"
        value={name}
        onChange={(e) => setName(e.target.value)}
        required
      />
      <input
        className="border px-2 py-1"
        placeholder="Email"
        type="email"
        value={email}
        onChange={(e) => setEmail(e.target.value)}
        required
      />
      <button
        className="bg-primary px-3 py-1 text-primary-foreground disabled:opacity-50"
        type="submit"
        disabled={createUser.isPending}
      >
        {createUser.isPending ? "Adding…" : "Add"}
      </button>
      {errorMessage && <p className="w-full text-destructive">{errorMessage}</p>}
    </form>
  );
}
