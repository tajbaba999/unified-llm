import { Waypoints } from "lucide-react"

import { LoginForm } from "@/components/login-form"

export default function LoginPage() {
  return (
    <div className="flex min-h-svh flex-col items-center justify-center p-6 md:p-10">
      <div className="flex w-full max-w-sm flex-col gap-10">
        <div className="flex items-center gap-2 self-center text-2xl font-semibold">
          <Waypoints className="size-7 text-sky-500" />
          Unified LLM
        </div>
        <LoginForm />
      </div>
    </div>
  )
}
