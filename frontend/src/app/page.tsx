import Link from "next/link";

export default function Home() {
  return (
    <main className="mx-auto w-full max-w-xl space-y-4 p-8">
      <h1 className="text-2xl font-semibold">Unified LLM</h1>
      <Link href="/users" className="underline">
        Users
      </Link>
    </main>
  );
}
