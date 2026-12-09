// The few Node APIs the E2E harness uses; the app has no `@types/node` (no new dependency for it).
declare module "node:fs" {
  export function copyFileSync(from: string, to: string): void;
  export function existsSync(path: string): boolean;
  export function mkdtempSync(prefix: string): string;
  export function readFileSync(path: string, encoding: "utf8"): string;
  export function rmSync(path: string, options?: { recursive?: boolean; force?: boolean }): void;
}
declare module "node:os" {
  export function tmpdir(): string;
}
declare module "node:path" {
  export function join(...parts: string[]): string;
}
declare const process: {
  cwd(): string;
  env: Record<string, string | undefined>;
};
declare module "node:child_process" {
  export interface ChildProcess {
    kill(signal?: string): boolean;
    stdout: { on(event: "data", listener: (chunk: { toString(): string }) => void): void } | null;
    on(event: "exit", listener: () => void): void;
  }
  export function spawn(
    command: string,
    args: string[],
    options: {
      env?: Record<string, string>;
      stdio: "ignore" | ["ignore", "pipe", "ignore"];
    },
  ): ChildProcess;
}
