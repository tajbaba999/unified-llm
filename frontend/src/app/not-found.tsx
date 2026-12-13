import Link from "next/link";
import { buttonVariants } from "@/components/ui/button";

export default function NotFound() {
  return (
    <div className="flex min-h-svh flex-col items-center justify-center gap-3 text-center">
      <h1 className="text-2xl font-semibold">Page not found</h1>
      <p className="text-sm text-muted-foreground">There&apos;s nothing at this address.</p>
      <Link href="/" className={buttonVariants({ variant: "outline" })}>
        Go to the dashboard
      </Link>
    </div>
  );
}
