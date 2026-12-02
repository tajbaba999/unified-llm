import createClient from "openapi-fetch";
import type { paths } from "./schema";

// Server components call Rust directly; the browser goes through the rewrite.
const baseUrl =
  typeof window === "undefined"
    ? (process.env.API_URL ?? "http://localhost:8000")
    : "";

export const api = createClient<paths>({ baseUrl });
