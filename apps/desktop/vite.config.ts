/// <reference types="vitest/config" />
import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

// The dev server port is fixed: tauri.conf.json's devUrl, the navigation guard and the E2E suite all name it.
export default defineConfig({
  plugins: [react(), tailwindcss()],
  // The client package is used from source through an alias until DevOps links it as a workspace dependency.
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
