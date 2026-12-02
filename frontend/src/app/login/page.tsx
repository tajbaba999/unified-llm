import Image from "next/image"

import { LoginForm } from "@/components/login-form"

export default function LoginPage() {
  return (
    <div className="flex min-h-svh flex-col items-center justify-center p-6 md:p-10">
      <div className="flex w-full max-w-sm flex-col gap-10">
        <div className="flex items-center gap-2 self-center text-2xl font-semibold">
          {/* alt="" because the name is written right next to it. logo-dark.png is the
              same logo with its navy lifted so it stays visible on the dark background. */}
          <Image src="/logo.png" alt="" width={338} height={178} className="h-9 w-auto dark:hidden" />
          <Image src="/logo-dark.png" alt="" width={338} height={178} className="hidden h-9 w-auto dark:block" />
          Unified LLM
        </div>
        <LoginForm />
      </div>
    </div>
  )
}
