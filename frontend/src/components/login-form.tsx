"use client"

import { useState, type FormEvent } from "react"
import { useRouter } from "next/navigation"
import { KeyRound } from "lucide-react"
import { cn } from "cn"

import { ApiError, errorMessage } from "@/api/client"
import { useLogin } from "@/api/queries/auth"

import { Button } from "@/components/ui/button"
import { Field, FieldGroup, FieldLabel } from "@/components/ui/field"
import { Input } from "@/components/ui/input"

export function LoginForm({
  className,
  ...props
}: React.ComponentProps<"div">) {
  const router = useRouter()
  const login = useLogin()
  const [email, setEmail] = useState("")
  const [password, setPassword] = useState("")

  function onSubmit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault()
    login.mutate(
      { email, password },
      {
        onSuccess: () =>
          router.replace(safeNext(new URLSearchParams(window.location.search).get("next"))),
      },
    )
  }

  return (
    <div className={cn("flex flex-col gap-8", className)} {...props}>
      <div className="flex flex-col gap-2 text-center">
        <h1 className="text-2xl font-semibold">Sign in to your account</h1>
        <p className="text-muted-foreground">
          Welcome back! Please enter your details.
        </p>
      </div>
      {/* Controlled inputs without `name`: even a submit before JavaScript loads
          can't put the password in the URL. */}
      <form onSubmit={onSubmit}>
        <FieldGroup>
          <Field>
            <FieldLabel htmlFor="email">Email</FieldLabel>
            <Input
              id="email"
              type="email"
              autoComplete="username"
              placeholder="you@company.com"
              className="h-10"
              value={email}
              onChange={(e) => setEmail(e.target.value)}
              required
            />
          </Field>
          <Field>
            <div className="flex items-center">
              <FieldLabel htmlFor="password">Password</FieldLabel>
              {/* Native popover: no self-service reset, admins reset passwords */}
              <button
                type="button"
                popoverTarget="forgot-password"
                className="ml-auto text-sm text-muted-foreground hover:text-foreground"
              >
                Forgot?
              </button>
              <div
                id="forgot-password"
                popover="auto"
                className="m-auto max-w-xs rounded-lg border bg-popover p-4 text-sm text-popover-foreground shadow-lg"
              >
                Ask your administrator to reset your password.
              </div>
            </div>
            <Input
              id="password"
              type="password"
              autoComplete="current-password"
              placeholder="••••••••"
              className="h-10"
              value={password}
              onChange={(e) => setPassword(e.target.value)}
              required
            />
          </Field>
          {login.error && (
            <p role="alert" className="text-sm text-destructive">
              {login.error instanceof ApiError && login.error.status === 401
                ? "Invalid email or password."
                : errorMessage(login.error)}
            </p>
          )}
          <Button type="submit" className="h-10 w-full" disabled={login.isPending}>
            {login.isPending ? "Signing in…" : "Sign in"}
          </Button>
          <div className="flex items-center gap-4 text-sm text-muted-foreground">
            <span className="flex-1 border-t border-dashed border-muted-foreground/40" />
            OR
            <span className="flex-1 border-t border-dashed border-muted-foreground/40" />
          </div>
          {/* Disabled until the backend supports SSO */}
          <Button type="button" disabled className="h-10 w-full">
            <KeyRound />
            Continue with SSO
          </Button>
        </FieldGroup>
      </form>
      <p className="text-center text-sm text-muted-foreground">
        Don&apos;t have access? Contact your administrator.
      </p>
    </div>
  )
}

/** Where to go after login: only paths on this site ("/keys"), never "//evil.com" or "/\\evil.com". */
function safeNext(next: string | null): string {
  return next && next.startsWith("/") && !next.startsWith("//") && !next.startsWith("/\\")
    ? next
    : "/"
}
