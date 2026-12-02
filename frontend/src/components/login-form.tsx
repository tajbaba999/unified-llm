import { KeyRound } from "lucide-react"
import { cn } from "cn"

import { Button } from "@/components/ui/button"
import { Field, FieldGroup, FieldLabel } from "@/components/ui/field"
import { Input } from "@/components/ui/input"

export function LoginForm({
  className,
  ...props
}: React.ComponentProps<"div">) {
  return (
    <div className={cn("flex flex-col gap-8", className)} {...props}>
      <div className="flex flex-col gap-2 text-center">
        <h1 className="text-2xl font-semibold">Sign in to your account</h1>
        <p className="text-muted-foreground">
          Welcome back! Please enter your details.
        </p>
      </div>
      {/* No `name` attributes until this posts to the auth API:
          a plain browser submit would put the password in the URL. */}
      <form>
        <FieldGroup>
          <Field>
            <FieldLabel htmlFor="email">Email</FieldLabel>
            <Input
              id="email"
              type="email"
              autoComplete="username"
              placeholder="you@company.com"
              className="h-10"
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
              required
            />
          </Field>
          <Button type="submit" className="h-10 w-full">
            Sign in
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
