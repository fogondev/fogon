/// <reference types="vitest/config" />

import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

// What the sidebar shows (D137): the version from package.json, kept equal to the workspace's by `version.test.ts`,
// and the short commit, as `fogon --version` prints them. `FOGON_BUILD_COMMIT` forces the commit (a build from a
// tarball); without it or git, `unknown`.
const version: string = JSON.parse(
  readFileSync(new URL("package.json", import.meta.url).pathname, "utf8"),
).version;
function buildCommit(): string {
  const forced = process.env.FOGON_BUILD_COMMIT?.trim();
  if (forced) return forced.slice(0, 7);
  try {
    return (
      execFileSync("git", ["rev-parse", "--short=7", "HEAD"], {
        encoding: "utf8",
        stdio: ["ignore", "pipe", "ignore"],
      }).trim() || "unknown"
    );
  } catch {
    return "unknown";
  }
}

// The dev server port is fixed: tauri.conf.json's devUrl, the navigation guard and the E2E suite all name it.
export default defineConfig({
  plugins: [react(), tailwindcss()],
  define: {
    __FOGON_VERSION__: JSON.stringify(version),
    __FOGON_COMMIT__: JSON.stringify(buildCommit()),
  },
  // The client package is used from source through an alias until it is linked as a workspace dependency.
  resolve: {
    alias: {
      "@fogon/fogond-client": new URL("../../packages/fogond-client/src/index.ts", import.meta.url)
        .pathname,
    },
  },
  clearScreen: false,
  server: { port: 1420, strictPort: true, host: "localhost" },
  build: {
    outDir: "dist",
    // Fonts must be files served from the bundle: the CSP allows `font-src 'self'` and no `data:` fonts.
    assetsInlineLimit: 0,
    target: "es2023",
  },
  test: {
    environment: "jsdom",
    include: ["src/**/*.test.{ts,tsx}"],
    testTimeout: 60_000,
  },
});
