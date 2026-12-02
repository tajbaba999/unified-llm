import createClient from "openapi-fetch";
import type { paths } from "./schema";

// On the server, call Rust directly; in the browser, go through the Next.js rewrite.
const baseUrl =
  typeof window === "undefined"
    ? (process.env.API_URL ?? "http://localhost:8000")
    : "";

export const api = createClient<paths>({ baseUrl });

/** Error that keeps the HTTP status, so the UI can react to 409, 401, 403… */
export class ApiError extends Error {
  status: number;
  constructor(status: number, message: string) {
    super(message);
    this.status = status;
  }
}

/** A message to show for a failed request. 400 bodies are the server's explanation. */
export function errorMessage(error: unknown, conflict = "That already exists."): string {
  if (error instanceof ApiError) {
    if (error.status === 400) return error.message;
    if (error.status === 403) return "You don't have permission to do that.";
    if (error.status === 404) return "It no longer exists. Refresh and try again.";
    if (error.status === 409) return conflict;
  }
  return "Something went wrong. Please try again.";
}

/** Turn an openapi-fetch result into data, or throw ApiError (what TanStack Query expects). */
export async function unwrap<T>(
  request: Promise<{ data?: T; error?: unknown; response: Response }>,
): Promise<T> {
  const { data, error, response } = await request;
  if (!response.ok) {
    const message = typeof error === "string" ? error : response.statusText;
    throw new ApiError(response.status, message);
  }
  return data as T;
}
