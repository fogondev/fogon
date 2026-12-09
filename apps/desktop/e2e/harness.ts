import { type ChildProcess, spawn } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Page } from "@playwright/test";

/** The binary the CI job builds (`cargo build -p fogon-daemon`), relative to `apps/desktop`. */
const FOGOND = join(process.cwd(), "..", "..", "target", "debug", "fogond");

/** A real `fogond` on a temporary HOME, allowing the E2E app's origin. It starts in setup mode (no `factory.yaml`). */
export class Daemon {
  readonly home = mkdtempSync(join(tmpdir(), "fogon-e2e-"));
  private child: ChildProcess | undefined;

  /** Starts the daemon and waits until it has written its connection file. */
  async start(): Promise<void> {
    this.child = spawn(FOGOND, ["--port", "0", "--allow-origin", "http://localhost:1420"], {
      env: { PATH: process.env.PATH ?? "", HOME: this.home },
      stdio: "ignore",
    });
    for (let waited = 0; waited < 10_000 && !existsSync(this.connectionFile()); waited += 50) {
      await new Promise((resolve) => setTimeout(resolve, 50));
    }
  }

  /** Stops the daemon and removes the temporary HOME. */
  stop(): void {
    this.child?.kill("SIGTERM");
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
