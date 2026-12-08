// The few Node APIs the generator and its tests use; this package has no `@types/node` (no new dependency for it).
declare module "node:fs" {
  export function readFileSync(path: string | URL, encoding: "utf8"): string;
  export function writeFileSync(path: string | URL, data: string): void;
  export function mkdirSync(path: string | URL, options?: { recursive: boolean }): void;
}
