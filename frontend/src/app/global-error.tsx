"use client";

/** Last resort when the root layout itself fails; it replaces the whole document */
export default function GlobalError({ retry }: { error: unknown; retry: () => void }) {
  return (
    <html lang="en">
      <body
        style={{
          fontFamily: "system-ui, sans-serif",
          display: "grid",
          placeItems: "center",
          minHeight: "100vh",
          margin: 0,
        }}
      >
        <div style={{ textAlign: "center" }}>
          <h2>Unified LLM hit a problem</h2>
          <button type="button" onClick={() => retry()} style={{ padding: "6px 14px" }}>
            Try again
          </button>
        </div>
      </body>
    </html>
  );
}
