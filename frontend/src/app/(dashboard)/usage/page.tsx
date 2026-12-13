import { redirect } from "next/navigation";

// Usage is the home page now; keeps old links working
export default function UsagePage() {
  redirect("/");
}
