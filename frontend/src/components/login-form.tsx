"use client"

import { Suspense, useState, type FormEvent } from "react"
import { useRouter, useSearchParams } from "next/navigation"
import { KeyRound } from "lucide-react"
import { cn } from "cn"

import { ApiError, errorMessage } from "@/api/client"
import { useLogin, useSsoStatus } from "@/api/queries/auth"

import { Button } from "@/components/ui/button"
import { Field, FieldGroup, FieldLabel } from "@/components/ui/field"
import { Input } from "@/components/ui/input"

export function LoginForm({
  className,
  ...props
}: React.ComponentProps<"div">) {
  const router = useRouter()
  const login = useLogin()
  const sso = useSsoStatus()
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

  function continueWithSso() {
    const next = safeNext(new URLSearchParams(window.location.search).get("next"))
    // A full page load: the identity provider's sign-in page lives on another site
    window.location.assign(`/api/v1/auth/sso/login?next=${encodeURIComponent(next)}`)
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
          {/* Disabled until an admin sets up single sign-on (SSO_ISSUER on the API) */}
          <Button
            type="button"
            className="h-10 w-full"
            disabled={!sso.data?.enabled}
            title={sso.data?.enabled ? undefined : "Single sign-on isn't set up"}
            onClick={continueWithSso}
          >
            <KeyRound />
            Continue with SSO
          </Button>
          {/* Reads the URL, so it renders in the browser; the rest of the page is prerendered */}
          <Suspense fallback={null}>
            <SsoError />
          </Suspense>
        </FieldGroup>
      </form>
      <p className="text-center text-sm text-muted-foreground">
        Don&apos;t have access? Contact your administrator.
      </p>
    </div>
  )
}

const ssoErrors: Record<string, string> = {
  denied: "Sign-in was cancelled.",
  expired: "That sign-in expired or was started in another browser. Please try again.",
  no_account: "You don't have access yet. Ask your administrator to add you.",
  unavailable: "Single sign-on isn't available right now. Please try again later.",
  failed: "Single sign-on didn't work. Try again, or ask your administrator.",
}

/** Why the last single sign-on didn't work, from `?sso_error=` (set by the API). */
function SsoError() {
  const reason = useSearchParams().get("sso_error")
  if (!reason) return null
  return (
    <p role="alert" className="text-sm text-destructive">
      {ssoErrors[reason] ?? ssoErrors.failed}
    </p>
  )
}

/** Where to go after login: only paths on this site ("/keys"), never "//evil.com" or "/\\evil.com". */
function safeNext(next: string | null): string {
  return next && next.startsWith("/") && !next.startsWith("//") && !next.startsWith("/\\")
    ? next
    : "/"
}
