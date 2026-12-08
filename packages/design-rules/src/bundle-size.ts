// The bundle-size budget: the gzipped startup set of `apps/desktop/dist` must stay under the budget.
// Startup set = the scripts and stylesheets `index.html` loads, plus every chunk it preloads. Screens are lazy
// routes, so they are not in it; fonts are not in it either (the webview loads them on demand).
import { readdirSync, readFileSync, statSync } from "node:fs";
import { gzipSync } from "node:zlib";

/** One measured file: its path inside `dist` and its gzipped size. */
export interface Measured {
  path: string;
  gzipBytes: number;
}

/** The result of a measurement: the startup set and the largest files of the whole build. */
export interface Report {
  startup: Measured[];
  startupBytes: number;
  largest: Measured[];
}

/** The files `index.html` loads at startup: `<script src>`, `<link rel="stylesheet">`, `<link rel="modulepreload">`. */
export function startupPaths(indexHtml: string): string[] {
  const paths = new Set<string>();
  for (const tag of indexHtml.match(/<(?:script|link)\b[^>]*>/g) ?? []) {
    const isScript = tag.startsWith("<script");
    const rel = /\brel\s*=\s*["']([^"']*)["']/.exec(tag)?.[1] ?? "";
    if (!isScript && rel !== "stylesheet" && rel !== "modulepreload") {
      continue;
    }
    const url = /\b(?:src|href)\s*=\s*["']([^"']*)["']/.exec(tag)?.[1];
    if (url !== undefined && !/^(?:[a-z]+:)?\/\//i.test(url)) {
      paths.add(url.replace(/^\.?\//, ""));
    }
  }
  return [...paths];
}

function listFiles(dir: URL, rel: string, out: string[]): void {
  for (const entry of readdirSync(dir)) {
    const path = rel === "" ? entry : `${rel}/${entry}`;
    if (statSync(new URL(entry, dir)).isDirectory()) {
      listFiles(new URL(`${entry}/`, dir), path, out);
    } else {
      out.push(path);
    }
  }
}

/** Measures a built `dist` directory (a URL ending in `/`). */
export function measureDist(dist: URL, largestCount = 8): Report {
  const size = (path: string): Measured => ({
    path,
    gzipBytes: gzipSync(readFileSync(new URL(path, dist))).length,
  });
  const startup = startupPaths(readFileSync(new URL("index.html", dist), "utf8")).map(size);
  const all: string[] = [];
  listFiles(dist, "", all);
  const largest = all
    .map(size)
    .sort((a, b) => b.gzipBytes - a.gzipBytes)
    .slice(0, largestCount);
  return { startup, startupBytes: startup.reduce((sum, file) => sum + file.gzipBytes, 0), largest };
}

/** The budget file's shape. */
export interface Budget {
  startupGzipKB: number;
}

/** Judges a report against the budget; `ok` is false above it. `lines` is what the CLI prints. */
export function judge(report: Report, budget: Budget): { ok: boolean; lines: string[] } {
  const limit = budget.startupGzipKB * 1024;
  const kb = (bytes: number) => `${(bytes / 1024).toFixed(1)} KB`;
  const ok = report.startupBytes <= limit;
  const lines = [
    `Startup set (gzip): ${kb(report.startupBytes)} of ${budget.startupGzipKB} KB budget: ${ok ? "ok" : "OVER BUDGET"}`,
    ...report.startup.map((file) => `  startup  ${kb(file.gzipBytes).padStart(10)}  ${file.path}`),
    "Largest files (gzip):",
    ...report.largest.map((file) => `  ${kb(file.gzipBytes).padStart(10)}  ${file.path}`),
  ];
  if (!ok) {
    lines.push(
      "Fix: lazy-load the screen or library behind a route, or drop the dependency. Raising the budget needs a line in the PR saying why.",
    );
  }
  return { ok, lines };
}
