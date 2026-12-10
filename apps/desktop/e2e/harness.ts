import { type ChildProcess, execFileSync, spawn } from "node:child_process";
import {
  closeSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  openSync,
  readFileSync,
  realpathSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Page } from "@playwright/test";

/** The binary the CI job builds (`cargo build -p fogon-daemon`), relative to `apps/desktop`. */
const FOGOND = join(process.cwd(), "..", "..", "target", "debug", "fogond");

const ROOT = join(process.cwd(), "..", "..");
const FOGON = join(ROOT, "target", "debug", "fogon");
const EMULATOR = join(ROOT, "target", "debug", "fogon-multica-emulator");
const BRIGADE_SEED = join(
  ROOT,
  "crates",
  "fogon-multica-emulator",
  "examples",
  "handmade-brigade.json",
);

/** A real `fogond` on a temporary HOME, allowing the E2E app's origin. By default it starts in setup mode (no `factory.yaml`). */
export class Daemon {
  readonly home: string;
  private child: ChildProcess | undefined;

  /** `home` is a HOME that already holds a kitchen (then `env` and `args` make the daemon connect to it). */
  constructor(
    home?: string,
    private readonly env: Record<string, string> = {},
    private readonly args: string[] = [],
  ) {
    this.home = home ?? mkdtempSync(join(tmpdir(), "fogon-e2e-"));
  }

  /** Starts the daemon and waits until it has written its connection file. */
  async start(): Promise<void> {
    this.child = spawn(
      FOGOND,
      ["--port", "0", "--allow-origin", "http://localhost:1420", ...this.args],
      {
        env: { PATH: process.env.PATH ?? "", HOME: this.home, ...this.env },
        stdio: "ignore",
      },
    );
    for (let waited = 0; waited < 10_000 && !existsSync(this.connectionFile()); waited += 50) {
      await new Promise((resolve) => setTimeout(resolve, 50));
    }
  }

  /**
   * A git clone inside this HOME with a GitHub `origin`, as the folder a human opens (the daemon reads `.git/config`).
   * Returns its canonical path. `withFogon` adds a `.fogon/project.yaml` so the folder already is a Fogón project.
   */
  makeClone(name: string, options: { withFogon?: boolean } = {}): string {
    const folder = join(realpathSync(this.home), name);
    mkdirSync(folder, { recursive: true });
    const git = (...args: string[]) =>
      execFileSync("git", ["-C", folder, ...args], { stdio: "ignore" });
    git("init", "-q");
    git("remote", "add", "origin", `https://github.com/acme/${name}.git`);
    if (options.withFogon) {
      mkdirSync(join(folder, ".fogon"), { recursive: true });
      writeFileSync(
        join(folder, ".fogon", "project.yaml"),
        `schema: 1\nname: ${name}\nrepos:\n  - url: https://github.com/acme/${name}\n    home: true\nbase_branch: develop\n`,
      );
    }
    return realpathSync(folder);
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

const TOKEN = "mul_e2e_placeholder_token";
/** A Multica user that is not the human: the chat guard (D32) refuses a runtime owned by the human. */
const BRIGADE_USER = "00000000-0000-4000-8000-0000000e0002";
/** The id of the Chief of Staff in `handmade-brigade.json`; the scripted replies are keyed by it. */
const CHIEF_OF_STAFF = "00000000-0000-4000-8000-00000000000a";

/** The v1 brigade of the world: factory name, role and the id of the agent it adopts in the seed. */
const AGENTS = [
  ["chief-of-staff", CHIEF_OF_STAFF],
  ["developer", "00000000-0000-4000-8000-00000000000c"],
  ["qa", "00000000-0000-4000-8000-00000000000f"],
  ["ci-gate", "00000000-0000-4000-8000-00000000000d"],
] as const;
const PROJECT_ID = "00000000-0000-4000-8000-00000000001e";

/**
 * A whole kitchen on a temporary HOME: the real Multica emulator seeded from `handmade-brigade.json` (with the
 * scripted Chief of Staff replies), a `factory.yaml` for the project `fogon`, the state brought to synced by the real
 * `fogon adopt` and `fogon sync --apply`, and a connected `fogond` (not setup mode).
 */
export class Kitchen {
  readonly daemon: Daemon;
  private readonly home = mkdtempSync(join(tmpdir(), "fogon-e2e-kitchen-"));
  private emulator: ChildProcess | undefined;
  private emulatorUrl = "";

  /**
   * `replies` are the scripted Chief of Staff replies, one per message the human sends; `comments` are the comments
   * the issues already hold (issue id → comments, as the seed's `comments` says); `shape` changes the rest of the
   * seed before the emulator reads it (the screens spec adds issues, runs and messages).
   */
  constructor(
    private readonly replies: string[],
    private readonly comments: Record<string, unknown[]> = {},
    private readonly shape: (seed: Record<string, unknown>) => void = () => {},
  ) {
    this.daemon = new Daemon(this.home, { MULTICA_API_TOKEN: TOKEN, TZ: "UTC" }, [
      "--poll-interval",
      "5",
    ]);
  }

  async start(): Promise<void> {
    const seed = JSON.parse(readFileSync(BRIGADE_SEED, "utf8")) as Record<string, unknown>;
    seed.token = TOKEN;
    const [runtime] = seed.runtimes as Array<Record<string, unknown>>;
    if (runtime) {
      runtime.owner_id = BRIGADE_USER;
    }
    seed.comments = this.comments;
    seed.chat_scripts = { [CHIEF_OF_STAFF]: this.replies.map((content) => ({ content })) };
    this.shape(seed);
    writeFileSync(join(this.home, "seed.json"), JSON.stringify(seed));

    const url = await this.startEmulator();
    this.emulatorUrl = url;
    const state = join(this.home, ".fogon", "state.db");
    mkdirSync(join(this.home, ".fogon"), { recursive: true });
    writeFileSync(join(this.home, ".fogon", "factory.yaml"), factory(url));
    const fogon = (...args: string[]): string =>
      execFileSync(FOGON, [...args, "--state", state], {
        env: { PATH: process.env.PATH ?? "", HOME: this.home, MULTICA_API_TOKEN: TOKEN },
        encoding: "utf8",
      });
    for (const [name, id] of AGENTS) {
      fogon("adopt", "agent", name, id);
    }
    fogon("adopt", "project", "fogon", PROJECT_ID);
    const plan = fogon("sync");
    const fingerprint = /fogon sync --apply (\S+)/.exec(plan)?.[1];
    if (!fingerprint) {
      throw new Error(`fogon sync printed no fingerprint:\n${plan}`);
    }
    fogon("sync", "--apply", fingerprint, "--confirm-deletes");

    await this.daemon.start();
  }

  /** Waits until the daemon has read the messages of the chat session from Multica at least once. */
  async waitForFirstPoll(): Promise<void> {
    for (let attempt = 0; attempt < 200; attempt += 1) {
      const log = (await (
        await fetch(`${this.emulatorUrl}/_emulator/log`, {
          headers: { Authorization: `Bearer ${TOKEN}` },
        })
      ).json()) as { requests: Array<{ path?: string }> };
      if (log.requests.some((request) => request.path?.includes("/messages/page"))) {
        return;
      }
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
    throw new Error("the daemon never polled the chat session");
  }

  /** Waits until the daemon's thread of `project` holds a note of an issue (its first read of the comments is done). */
  async waitForNote(project = "fogon"): Promise<void> {
    const connection = JSON.parse(
      readFileSync(join(this.home, ".fogon", "fogond.json"), "utf8"),
    ) as { url: string; token: string };
    for (let attempt = 0; attempt < 300; attempt += 1) {
      const response = await fetch(`${connection.url}/v1/chat/${project}/messages`, {
        headers: { Authorization: `Bearer ${connection.token}` },
      });
      if (response.status === 200) {
        const thread = (await response.json()) as { messages: Array<{ source: string }> };
        if (thread.messages.some((m) => m.source === "issue")) {
          return;
        }
      }
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
    throw new Error("the daemon never read the note of the issue");
  }

  /** The bodies of the comments the daemon posted to Multica, with the issue they went to. */
  async postedComments(): Promise<Array<{ path: string; body: Record<string, unknown> }>> {
    const log = (await (
      await fetch(`${this.emulatorUrl}/_emulator/log`, {
        headers: { Authorization: `Bearer ${TOKEN}` },
      })
    ).json()) as { requests: Array<{ method?: string; path?: string; body?: string }> };
    return log.requests
      .filter((r) => r.method === "POST" && r.path?.endsWith("/comments"))
      .map((r) => ({ path: r.path ?? "", body: JSON.parse(r.body ?? "{}") }));
  }

  /**
   * Ends the running turn of the scripted Chief of Staff: its next reply is posted to the project's chat session.
   * The emulator holds a turn (the thinking state) until this is called, so the spec decides when the reply lands.
   * A queued task becomes running at the next request, so a 409 is retried for a moment.
   */
  async finishTurn(project = "fogon"): Promise<void> {
    const connection = JSON.parse(
      readFileSync(join(this.home, ".fogon", "fogond.json"), "utf8"),
    ) as { url: string; token: string };
    const chat = (await (
      await fetch(`${connection.url}/v1/chat/${project}`, {
        headers: { Authorization: `Bearer ${connection.token}` },
      })
    ).json()) as { session: { id: string } };
    for (let attempt = 0; attempt < 40; attempt += 1) {
      const response = await fetch(
        `${this.emulatorUrl}/_emulator/chat/sessions/${chat.session.id}/finish`,
        { method: "POST", headers: { Authorization: `Bearer ${TOKEN}` } },
      );
      if (response.status === 200) {
        return;
      }
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
    throw new Error("the emulator never had a running turn to finish");
  }

  stop(): void {
    this.daemon.stop();
    this.emulator?.kill("SIGTERM");
    rmSync(this.home, { recursive: true, force: true });
  }

  private async startEmulator(): Promise<string> {
    const out = join(this.home, "emulator.out");
    const fd = openSync(out, "w");
    this.emulator = spawn(EMULATOR, ["--seed", join(this.home, "seed.json")], {
      env: { PATH: process.env.PATH ?? "" },
      stdio: ["ignore", fd, "ignore"],
    });
    closeSync(fd);
    for (let waited = 0; waited < 10_000; waited += 50) {
      const url = /listening on (http:\/\/127\.0\.0\.1:\d+)/.exec(readFileSync(out, "utf8"))?.[1];
      if (url) {
        return url;
      }
      await new Promise((resolve) => setTimeout(resolve, 50));
    }
    throw new Error("the Multica emulator did not report its URL");
  }
}

function factory(url: string): string {
  const agents = AGENTS.map(
    ([name]) => `  - {name: ${name}, role: ${name}, provider: claude-code, runtime: local}`,
  ).join("\n");
  return `orchestrator:
  type: multica
  url: ${url}
  token: \${MULTICA_API_TOKEN}
  workspace: fogondev
providers: [claude-code]
memory:
  repo: https://github.com/fogondev/brigade-memory
runtimes:
  - name: local
    type: host
    machine: m1
agents:
${agents}
projects:
  - name: fogon
    repos:
      - url: https://github.com/fogondev/fogon
        home: true
    team: [${AGENTS.map(([name]) => name).join(", ")}]
`;
}
