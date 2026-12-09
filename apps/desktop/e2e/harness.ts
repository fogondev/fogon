import { type ChildProcess, spawn } from "node:child_process";
import { copyFileSync, existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Page } from "@playwright/test";

/** The binary the CI job builds (`cargo build -p fogon-daemon`), relative to `apps/desktop`. */
const FOGOND = join(process.cwd(), "..", "..", "target", "debug", "fogond");

/** The Multica emulator the CI job builds (`cargo build -p fogon-multica-emulator`). */
const EMULATOR = join(process.cwd(), "..", "..", "target", "debug", "fogon-multica-emulator");

/** The emulator's example seed and the factory file that matches it. */
const EXAMPLES = join(process.cwd(), "..", "..", "crates", "fogon-multica-emulator", "examples");

/** The token the example seed accepts. */
const EMULATOR_TOKEN = "mul_placeholder_token";

/**
 * A real `fogond` on a temporary HOME, allowing the E2E app's origin. By default it starts in setup mode (no
 * `factory.yaml`); with `seeded` it starts the Multica emulator first and a `factory.yaml` that points at it.
 */
export class Daemon {
  readonly home = mkdtempSync(join(tmpdir(), "fogon-e2e-"));
  private child: ChildProcess | undefined;
  private emulator: ChildProcess | undefined;

  constructor(private readonly options: { seeded?: boolean } = {}) {}

  /** Starts the emulator (when seeded) and returns the environment and arguments of the daemon. */
  private async seed(): Promise<{ env: Record<string, string>; args: string[] }> {
    if (this.options.seeded !== true) {
      return { env: {}, args: [] };
    }
    const emulator = spawn(EMULATOR, ["--seed", join(EXAMPLES, "handmade-brigade.json")], {
      stdio: ["ignore", "pipe", "ignore"],
    });
    this.emulator = emulator;
    const url = await new Promise<string>((resolve, reject) => {
      emulator.stdout?.on("data", (chunk: { toString(): string }) => {
        const match = /listening on (http:\/\/\S+)/.exec(chunk.toString());
        if (match?.[1] !== undefined) {
          resolve(match[1]);
        }
      });
      emulator.on("exit", () => reject(new Error("the emulator exited")));
    });
    const config = join(this.home, "factory.yaml");
    copyFileSync(join(EXAMPLES, "factory.yaml"), config);
    return {
      args: ["--config", config],
      env: {
        FOGON_EMULATOR_URL: url,
        FOGON_EMULATOR_TOKEN: EMULATOR_TOKEN,
        FOGON_EMULATOR_WORKSPACE: "fogondev",
        // A folder instead of the machine's keychain, which the daemon reads for "token stored".
        FOGON_TEST_CREDENTIAL_STORE: this.home,
      },
    };
  }

  /** Starts the daemon and waits until it has written its connection file. */
  async start(): Promise<void> {
    const seeded = await this.seed();
    this.child = spawn(
      FOGOND,
      ["--port", "0", "--allow-origin", "http://localhost:1420", ...seeded.args],
      { env: { PATH: process.env.PATH ?? "", HOME: this.home, ...seeded.env }, stdio: "ignore" },
    );
    for (let waited = 0; waited < 10_000 && !existsSync(this.connectionFile()); waited += 50) {
      await new Promise((resolve) => setTimeout(resolve, 50));
    }
  }

  /** Stops the daemon and removes the temporary HOME. */
  stop(): void {
    this.child?.kill("SIGTERM");
    this.emulator?.kill("SIGTERM");
    rmSync(this.home, { recursive: true, force: true });
  }

  /** The token of this daemon, for the "nothing stored" checks. */
  token(): string {
    return (JSON.parse(readFileSync(this.connectionFile(), "utf8")) as { token: string }).token;
  }

  private connectionFile(): string {
    return join(this.home, ".fogon", "fogond.json");
  }

  /**
   * Gives the page the `e2e` connection provider: the answer the Tauri command would give from the file of this
   * HOME, or `not_running` while there is none.
   */
  async provideTo(page: Page): Promise<void> {
    await page.exposeFunction("__FOGON_E2E_CONNECTION__", () => {
      if (!existsSync(this.connectionFile())) {
        return { status: "not_running", reason: "missing_file" };
      }
      const file = JSON.parse(readFileSync(this.connectionFile(), "utf8")) as {
        url: string;
        token: string;
        pid: number;
        started_at: string;
      };
      return {
        status: "ok",
        url: file.url,
        token: file.token,
        pid: file.pid,
        started_at: file.started_at,
      };
    });
  }
}
