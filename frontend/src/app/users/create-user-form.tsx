"use client";

import { useState, type FormEvent } from "react";
import { useRouter } from "next/navigation";
import { api } from "@/api/client";

export default function CreateUserForm() {
  const router = useRouter();
  const [name, setName] = useState("");
  const [email, setEmail] = useState("");
  const [error, setError] = useState<string | null>(null);

  async function onSubmit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    setError(null);
    const res = await api
      .POST("/api/v1/users", { body: { name, email } })
      .catch(() => null);
    if (!res) return setError("Could not reach the API");
    if (res.response.status === 409) return setError("Email already exists");
    if (!res.response.ok) return setError("Something went wrong");
    setName("");
    setEmail("");
    router.refresh(); // re-runs the server component → list updates
  }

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
      <button className="bg-black px-3 py-1 text-white" type="submit">
        Add
      </button>
      {error && <p className="w-full text-red-600">{error}</p>}
    </form>
  );
}
