// The few Node APIs the rules and the bundle check use; this package has no `@types/node` (no new dependency for it).
declare module "node:fs" {
  export function readFileSync(path: string | URL, encoding: "utf8"): string;
  export function readFileSync(path: string | URL): Uint8Array;
  export function readdirSync(path: string | URL): string[];
  export function statSync(path: string | URL): { isDirectory(): boolean };
}
declare module "node:zlib" {
  export function gzipSync(data: Uint8Array | string): Uint8Array;
}
declare module "node:process" {
  const process: {
    argv: string[];
    exitCode: number | undefined;
    stdout: { write(text: string): boolean };
  };
  export default process;
}
