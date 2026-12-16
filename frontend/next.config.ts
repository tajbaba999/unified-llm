import type { NextConfig } from "next";

// Rewrites are baked in at `next build`, so Docker passes API_URL as a build arg.
const API_URL = process.env.API_URL ?? "http://localhost:8000";

const nextConfig: NextConfig = {
  output: "standalone", // small self-contained server for Docker
  cacheComponents: true,
  partialPrefetching: true,
  turbopack: {
    rules: {
      "*.css": {
        loaders: ["@tailwindcss/turbopack"],
        as: "*.css",
      },
    },
  },
  async rewrites() {
    return [
      { source: "/api/v1/:path*", destination: `${API_URL}/api/v1/:path*` },
      { source: "/benchmarks", destination: "/benchmarks.html" },
    ];
  },
};

export default nextConfig;
