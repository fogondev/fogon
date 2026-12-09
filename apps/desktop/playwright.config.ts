import { defineConfig } from "@playwright/test";

// E2E runs the web app in `e2e` mode on the dev server's fixed port. Every request must stay on localhost:1420
// (and later the fogond port); the specs fail on any other host.
export default defineConfig({
  testDir: "e2e",
  outputDir: "e2e/test-results",
  fullyParallel: true,
  reporter: [["list"]],
  use: { baseURL: "http://localhost:1420", trace: "off" },
  projects: [{ name: "chromium", use: { browserName: "chromium" } }],
  webServer: {
    command: "pnpm exec vite --mode e2e",
    url: "http://localhost:1420",
    reuseExistingServer: false,
    timeout: 120_000,
  },
});
