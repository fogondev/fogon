import { defineConfig } from "vitest/config";

export default defineConfig({
  test: {
    environment: "jsdom",
    include: ["src/**/*.test.{ts,tsx}"],
    setupFiles: ["./src/test-setup.ts"],
    // The tests read brand.css as text to check it against tokens.json; process it rather than stub it.
    css: true,
  },
});
