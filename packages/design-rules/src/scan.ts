// Shared by every design rule: a walker over the source tree and a small JSX tag scanner.
// The scanner is deliberately simple (no parser, no new dependency): it finds `<Name ...>` openings, reads their
// attributes up to the closing `>` while skipping quoted strings and `{...}` expressions, and reports the line.
import { readdirSync, readFileSync, statSync } from "node:fs";

/** A source file: its repository-relative path (forward slashes) and its text. */
export interface SourceFile {
  path: string;
  text: string;
}

/** One broken rule: where, and what to do instead. The message always names the fix. */
export interface Violation {
  rule: string;
  path: string;
  line: number;
  message: string;
}

/** A JSX opening tag found in a file. */
export interface Tag {
  name: string;
  /** The raw text between the tag name and the closing `>`. */
  attrs: string;
  line: number;
}

const SKIPPED_DIRS = new Set([
  "node_modules",
  "dist",
  "dist-test",
  "target",
  "coverage",
  "generated",
  "gen",
]);
const SOURCE_EXT = /\.(ts|tsx|css)$/;
const TEST_FILE = /\.test\.(ts|tsx)$/;

/** The repository root, found from this file's location (`packages/design-rules/src`). */
export const REPO_ROOT = new URL("../../../", import.meta.url);

function walk(dir: URL, rel: string, out: SourceFile[]): void {
  for (const entry of readdirSync(dir)) {
    if (SKIPPED_DIRS.has(entry)) {
      continue;
    }
    const url = new URL(entry, dir);
    const path = rel === "" ? entry : `${rel}/${entry}`;
    if (statSync(url).isDirectory()) {
      walk(new URL(`${entry}/`, dir), path, out);
    } else if (SOURCE_EXT.test(entry) && !TEST_FILE.test(entry)) {
      out.push({ path, text: readFileSync(url, "utf8") });
    }
  }
}

/**
 * The app's source tree: `apps/desktop/src` and every `packages/<name>/src`, tests excluded.
 * The design-rules package itself is excluded: its fixtures and rule text name the patterns on purpose.
 */
export function readSourceTree(root: URL = REPO_ROOT): SourceFile[] {
  const files: SourceFile[] = [];
  const roots: string[] = ["apps/desktop/src"];
  for (const name of readdirSync(new URL("packages/", root))) {
    if (name !== "design-rules") {
      roots.push(`packages/${name}/src`);
    }
  }
  for (const rel of roots) {
    try {
      walk(new URL(`${rel}/`, root), rel, files);
    } catch {
      // A package without `src` yet has nothing to check.
    }
  }
  return files;
}

/** The 1-based line of a character offset. */
export function lineAt(text: string, offset: number): number {
  let line = 1;
  for (let i = 0; i < offset; i += 1) {
    if (text.charCodeAt(i) === 10) {
      line += 1;
    }
  }
  return line;
}

/** Finds the JSX opening tags (`<Button ...>`, `<select>`, `<h2 className=...>`) of a file. */
export function findTags(text: string): Tag[] {
  const tags: Tag[] = [];
  const opening = /<([A-Za-z][A-Za-z0-9.]*)(?=[\s/>])/g;
  for (let match = opening.exec(text); match !== null; match = opening.exec(text)) {
    const start = match.index + match[0].length;
    let depth = 0;
    let quote = "";
    let end = start;
    for (; end < text.length; end += 1) {
      const ch = text.charAt(end);
      if (quote !== "") {
        if (ch === quote) {
          quote = "";
        }
      } else if (ch === '"' || ch === "'" || ch === "`") {
        quote = ch;
      } else if (ch === "{") {
        depth += 1;
      } else if (ch === "}") {
        depth -= 1;
      } else if (ch === ">" && depth <= 0) {
        break;
      }
    }
    tags.push({
      name: match[1] ?? "",
      attrs: text.slice(start, end),
      line: lineAt(text, match.index),
    });
  }
  return tags;
}

/** The files of a path prefix, e.g. everything under `packages/ui/`. */
export function under(file: SourceFile, prefix: string): boolean {
  return file.path.startsWith(prefix);
}

/** Blanks out comments (keeping line numbers) so a rule does not trip over prose that names a pattern. */
export function stripComments(text: string): string {
  const blank = (s: string) => s.replaceAll(/[^\n]/g, " ");
  return text
    .replaceAll(/\/\*[\s\S]*?\*\//g, blank)
    .replaceAll(/(^|\s)\/\/[^\n]*/g, (m, lead: string) => lead + blank(m.slice(lead.length)));
}

/** A rule: a name (the test file's name), the fix its messages carry, and a check over source files. */
export interface Rule {
  name: string;
  check(files: SourceFile[]): Violation[];
}
