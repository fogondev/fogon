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
    await this.startWith([], {});
  }

  /** Starts the daemon with more options and variables (the remote orchestrator and its token). */
  async startWith(args: string[], env: Record<string, string>): Promise<void> {
    this.child = spawn(
      FOGOND,
      ["--port", "0", "--allow-origin", "http://localhost:1420", ...this.args, ...args],
      {
        env: { PATH: process.env.PATH ?? "", HOME: this.home, ...this.env, ...env },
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

  /** An authenticated call to this daemon, for what a spec seeds through its own API. */
  async request(method: string, path: string, body?: unknown): Promise<void> {
    const file = JSON.parse(readFileSync(this.connectionFile(), "utf8")) as {
      url: string;
      token: string;
    };
    const reply = await fetch(`${file.url}${path}`, {
      method,
      headers: { Authorization: `Bearer ${file.token}`, "Content-Type": "application/json" },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
    if (!reply.ok) {
      throw new Error(`${method} ${path}: ${reply.status} ${await reply.text()}`);
    }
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

/** A pull request as the `gh` stand-in serves it from GitHub's API. */
export interface GithubPull {
  /** `owner/name`. */
  repo: string;
  number: number;
  title: string;
  /** The head commit, 40 hex characters. */
  head: string;
  state?: "open" | "closed";
  merged?: boolean;
  /** The check runs of the head; `conclusion` is null while a run is not completed. */
  checks?: Array<{
    name: string;
    status: "queued" | "in_progress" | "completed";
    conclusion: string | null;
  }>;
  /** The reviews, oldest first, each by a different reviewer: `APPROVED`, `CHANGES_REQUESTED`, `COMMENTED`. */
  reviews?: string[];
  /** The pull request's description: the final check reads its `criteria` block. */
  description?: string;
  /** What GitHub says of the merge: `null` while it computes it (the default). */
  mergeable?: boolean | null;
}

/** A comparison of two commits (the pass's "changed after the checks"), as GitHub's compare answers it. */
export interface GithubComparison {
  repo: string;
  base: string;
  head: string;
  status: "ahead" | "behind" | "diverged" | "identical";
  files: string[];
}

/** What the `gh` stand-in knows of GitHub: anything else it answers with a 404. */
export interface GithubWorld {
  pulls: GithubPull[];
  comparisons?: GithubComparison[];
}

/** The body of every `gh api --method GET <path>` the daemon reads for `world`, keyed by that path. */
export function githubAnswers(world: GithubWorld): Record<string, unknown> {
  const answers: Record<string, unknown> = {};
  for (const pull of world.pulls) {
    const at = `repos/${pull.repo}`;
    answers[`${at}/pulls/${pull.number}`] = {
      number: pull.number,
      title: pull.title,
      state: pull.state ?? "open",
      merged: pull.merged ?? false,
      mergeable: pull.mergeable ?? null,
      mergeable_state: "clean",
      body: pull.description ?? null,
      head: { ref: `fogon/pr-${pull.number}`, sha: pull.head, repo: { full_name: pull.repo } },
      base: { ref: "develop", sha: "0".repeat(40), repo: { full_name: pull.repo } },
    };
    const runs = (pull.checks ?? []).map((check, index) => ({
      id: pull.number * 100 + index + 1,
      name: check.name,
      status: check.status,
      conclusion: check.conclusion,
      details_url: `https://github.com/${pull.repo}/actions/runs/${pull.number}/job/${index + 1}`,
      app: { id: 15368, slug: "github-actions" },
    }));
    answers[`${at}/commits/${pull.head}/check-runs?per_page=100&page=1`] = {
      total_count: runs.length,
      check_runs: runs,
    };
    answers[`${at}/pulls/${pull.number}/reviews?per_page=100&page=1`] = (pull.reviews ?? []).map(
      (state, index) => ({ id: index + 1, user: { id: 9000 + index }, state }),
    );
  }
  for (const comparison of world.comparisons ?? []) {
    const path = `repos/${comparison.repo}/compare/${comparison.base}...${comparison.head}?per_page=1`;
    answers[path] = {
      status: comparison.status,
      files: comparison.files.map((filename) => ({ filename })),
    };
  }
  return answers;
}

/** The file an answer of the stand-in lives in: its API path with the characters a file name cannot hold as `_`. */
const answerFile = (path: string) => path.replace(/[/?&=.]/g, "_");

/**
 * A `gh` stand-in in `dir` (put it first on the daemon's `PATH`): signed in (`gh auth status` exits 0), it answers
 * `gh api --method GET <path>` from `world` and anything else as GitHub's 404, and logs every call in `calls.log`.
 * A plain `sh` script with its answers in files, so it needs nothing beyond `/bin/sh`, `tr` and `cat`; it never
 * reaches GitHub and never reads a token.
 */
export function writeGhStandIn(dir: string, world: GithubWorld): void {
  mkdirSync(join(dir, "answers"), { recursive: true });
  for (const [path, body] of Object.entries(githubAnswers(world))) {
    writeFileSync(join(dir, "answers", answerFile(path)), JSON.stringify(body));
  }
  const gh = join(dir, "gh");
  writeFileSync(
    gh,
    [
      "#!/bin/sh",
      "# The E2E stand-in for GitHub's CLI (apps/desktop/e2e/harness.ts).",
      'here=$(dirname "$0")',
      `printf '%s\\n' "$*" >> "$here/calls.log"`,
      'if [ "$1" = auth ] && [ "$2" = status ]; then exit 0; fi',
      'if [ "$1" = api ] && [ "$2" = --method ] && [ "$3" = GET ]; then',
      `  answer="$here/answers/$(printf '%s' "$4" | tr '/?&=.' '_____')"`,
      '  if [ -f "$answer" ]; then cat "$answer"; exit 0; fi',
      '  echo "gh: Not Found (HTTP 404)" >&2',
      "  exit 1",
      "fi",
      'echo "gh stand-in: no answer for: $*" >&2',
      "exit 1",
      "",
    ].join("\n"),
  );
  execFileSync("chmod", ["755", gh], { stdio: "ignore" });
}

/** Extra parts of a {@link Kitchen}. */
export interface KitchenOptions {
  /** A signed-in `gh` stand-in that answers from this world (without it, the HOME's `gh` is signed out). */
  github?: GithubWorld;
}

/** The runs the hand-driven runtime can take at once. */
const CAPACITY = 4;

/** The parts of the orchestrator's answers the harness reads. */
interface Reply {
  token?: string;
  run?: { id: string };
  ticket?: { key: string };
}

/** A JSON call to the orchestrator; `null` for a `204`. */
async function call(
  base: string,
  token: string,
  method: string,
  path: string,
  body?: unknown,
): Promise<Reply | null> {
  const response = await fetch(`${base}${path}`, {
    method,
    headers: {
      Authorization: `Bearer ${token}`,
      "Content-Type": "application/json",
      "Fogon-Protocol": "1",
    },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  if (response.status === 204) {
    return null;
  }
  const text = await response.text();
  if (!response.ok) {
    throw new Error(`${method} ${path}: ${response.status} ${text}`);
  }
  return text === "" ? null : (JSON.parse(text) as Reply);
}

/** What a run does in a {@link World} before it ends (or does not end). */
export interface Turn {
  /** What the agent says last: the chat shows it as the answer. */
  said?: string;
  /** The tools the agent called, labelled as the runtime labels them. */
  tools?: string[];
  /** The pull requests it delivered. */
  pullRequests?: string[];
  /** How the run ends: `review` (default), `done`, `blocked` (a failed run) or `running` (it stays open). */
  ends?: "review" | "done" | "blocked" | "running";
  /** The tokens it used. */
  output?: number;
}

/** The orchestrator the kitchen runs on, and the runtime the test drives by hand (an agent's host). */
export class World {
  private runtimeToken = "";

  constructor(
    readonly url: string,
    private readonly admin: string,
  ) {}

  /** A call as the human's user. */
  api(method: string, path: string, body?: unknown): Promise<Reply | null> {
    return call(this.url, this.admin, method, path, body);
  }

  async register(): Promise<void> {
    const registration = await this.api("POST", "/v1/runtimes/tokens", { label: "e2e" });
    const registered = await call(
      this.url,
      String(registration?.token),
      "POST",
      "/v1/runtimes/register",
      {
        name: "hand",
        labels: [],
        providers: ["claude-code"],
        launchers: ["host"],
        capacity: CAPACITY,
      },
    );
    this.runtimeToken = String(registered?.token);
  }

  private runtime(method: string, path: string, body?: unknown) {
    return call(this.url, this.runtimeToken, method, path, body);
  }

  /** Claims the next queued run (waiting for it a moment), starts it and returns its id. */
  async claim(): Promise<string> {
    for (let attempt = 0; attempt < 50; attempt += 1) {
      const task = await this.runtime("POST", "/v1/runtime/claim", { free_slots: CAPACITY });
      if (task !== null) {
        const run = String(task.run?.id);
        await this.runtime("POST", `/v1/runs/${run}/start`);
        return run;
      }
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
    throw new Error("no run was queued");
  }

  /** Reports what the agent did in a claimed run and ends it as `turn` says. */
  async finish(run: string, turn: Turn): Promise<void> {
    const events: Array<{ seq: number; at: number; kind: string; payload: string }> = [];
    const add = (kind: string, payload: string) =>
      events.push({ seq: events.length + 1, at: Date.now(), kind, payload });
    for (const [index, label] of (turn.tools ?? []).entries()) {
      add("tool_use", JSON.stringify({ id: `c${index}`, label }));
    }
    if (turn.said !== undefined) {
      add("text", turn.said);
    }
    if (events.length > 0) {
      await this.runtime("POST", `/v1/runs/${run}/events`, { events });
    }
    const ends = turn.ends ?? "review";
    if (ends === "running") {
      return;
    }
    const output = turn.output ?? 1_000;
    await this.runtime("POST", `/v1/runs/${run}/complete`, {
      status: ends === "blocked" ? "failed" : "succeeded",
      usage: {
        input_tokens: 400,
        output_tokens: output,
        cache_read_tokens: output * 30,
        cache_creation_tokens: output * 2,
      },
      failure:
        ends === "blocked"
          ? { code: "agent_failed", text: "The agent could not finish." }
          : undefined,
      delivered: ends === "done" ? "done" : undefined,
      result: {
        summary: turn.said ?? "Done.",
        pull_requests: turn.pullRequests ?? [],
      },
    });
  }

  /** A ticket of `project` that went through a run: it ends as `turn` says. Returns its key. */
  async ticket(project: string, title: string, turn: Turn): Promise<string> {
    const posted = await this.api("POST", `/v1/projects/${project}/tickets`, {
      title,
      description: "",
      origin: "api",
      send_to_work: true,
    });
    const run = await this.claim();
    await this.finish(run, turn);
    return String(posted?.ticket?.key);
  }

  /** A ticket waiting for the agent (status `todo`). Create these after the runs: they are never claimed. */
  async waiting(project: string, title: string): Promise<string> {
    const posted = await this.api("POST", `/v1/projects/${project}/tickets`, {
      title,
      description: "",
      origin: "api",
      send_to_work: true,
    });
    return String(posted?.ticket?.key);
  }
}

/**
 * A whole kitchen on a temporary HOME: a real orchestrator (`fogon orchestrator serve`), a `factory.yaml` for the
 * project `fogon`, a runtime the test drives by hand, and a connected `fogond` in remote mode (not setup mode).
 */
export class Kitchen {
  readonly daemon: Daemon;
  private readonly home = mkdtempSync(join(tmpdir(), "fogon-e2e-kitchen-"));
  private orchestrator: ChildProcess | undefined;
  private world: World | undefined;
  private readonly replies: string[];

  /**
   * `replies` are what the agent answers to the messages the human sends in the chat, one per message, each when
   * the spec calls `finishTurn`; `shape` seeds the orchestrator (tickets, runs) before the daemon starts.
   */
  constructor(
    replies: string[],
    private readonly shape: (world: World) => Promise<void> = async () => {},
    private readonly options: KitchenOptions = {},
  ) {
    this.replies = [...replies];
    const env: Record<string, string> = { TZ: "UTC" };
    if (options.github !== undefined) {
      env.PATH = `${this.ghDir()}:${process.env.PATH ?? ""}`;
    }
    this.daemon = new Daemon(this.home, env, []);
  }

  /** The `gh` calls the stand-in answered, one argument line each (empty without a stand-in). */
  ghCalls(): string[] {
    const log = join(this.ghDir(), "calls.log");
    return existsSync(log) ? readFileSync(log, "utf8").split("\n").filter(Boolean) : [];
  }

  private ghDir(): string {
    return join(this.home, "gh-stand-in");
  }

  async start(): Promise<void> {
    if (this.options.github !== undefined) {
      writeGhStandIn(this.ghDir(), this.options.github);
    }
    const state = join(this.home, "orchestrator.db");
    const out = join(this.home, "orchestrator.out");
    const err = join(this.home, "orchestrator.err");
    const outFd = openSync(out, "w");
    const errFd = openSync(err, "w");
    this.orchestrator = spawn(
      FOGON,
      ["orchestrator", "serve", "--bind", "127.0.0.1:0", "--init-token", "--state", state],
      { env: { PATH: process.env.PATH ?? "", HOME: this.home }, stdio: ["ignore", outFd, errFd] },
    );
    closeSync(outFd);
    closeSync(errFd);
    let url = "";
    let token = "";
    for (let waited = 0; waited < 15_000 && (url === "" || token === ""); waited += 50) {
      url = /listening on (http:\/\/127\.0\.0\.1:\d+)/.exec(readFileSync(err, "utf8"))?.[1] ?? "";
      token = readFileSync(out, "utf8").trim();
      await new Promise((resolve) => setTimeout(resolve, 50));
    }
    if (url === "" || token === "") {
      throw new Error("the orchestrator did not report its URL and token");
    }
    mkdirSync(join(this.home, ".fogon"), { recursive: true });
    writeFileSync(join(this.home, ".fogon", "factory.yaml"), factory(url));
    this.world = new World(url, token);
    await this.world.api("PUT", "/v1/projects/fogon", {
      name: "fogon",
      key_prefix: "FOGO",
      max_concurrent_runs: 1,
      profile: { provider: "claude-code" },
    });
    await this.world.register();
    await this.shape(this.world);

    await this.daemon.startWith(["--launcher", "none"], {
      FOGON_ORCHESTRATOR_TOKEN: token,
    });
    // The daemon put the project at one run at a time; a run left open by the seed must not block the chat's turn.
    await this.waitForFirstPoll();
    await this.world.api("PUT", "/v1/projects/fogon", {
      name: "fogon",
      key_prefix: "FOGO",
      max_concurrent_runs: 6,
      profile: { provider: "claude-code" },
    });
  }

  /** The orchestrator the kitchen runs on, for what a spec seeds after the start. */
  get orchestratorWorld(): World {
    if (this.world === undefined) {
      throw new Error("the kitchen is not started");
    }
    return this.world;
  }

  /**
   * Files a problem as the agent's `report_problem` ends up (a `problem` event of its run), straight into the state
   * database, which fogond reads; fogond announces it on its next read. Needs the `sqlite3` command.
   */
  reportProblem(kind: string, summary: string, count = 1, project = "fogon"): void {
    const state = join(this.home, ".fogon", "state.db");
    const now = Date.now();
    const quote = (text: string) => `'${text.replaceAll("'", "''")}'`;
    execFileSync(
      "sqlite3",
      [
        state,
        `INSERT INTO problems (id, project, kind, summary, key, details, run, count, first_seen_at, last_seen_at, status, resolved_at) VALUES (${quote(
          `00000000-0000-4000-8000-${Math.floor(Math.random() * 2 ** 40)
            .toString(16)
            .padStart(12, "0")}`,
        )}, ${quote(project)}, ${quote(kind)}, ${quote(summary)}, ${quote(summary.toLowerCase())}, NULL, NULL, ${count}, ${now - 3_600_000}, ${now - 120_000}, 'open', NULL);`,
      ],
      { stdio: "ignore" },
    );
  }

  /** Waits until the daemon has read the orchestrator at least once. */
  async waitForFirstPoll(): Promise<void> {
    const connection = this.connection();
    for (let attempt = 0; attempt < 200; attempt += 1) {
      const health = (await (
        await fetch(`${connection.url}/v1/health`, {
          headers: { Authorization: `Bearer ${connection.token}` },
        })
      ).json()) as { collector: { last_success_at: string | null } };
      if (health.collector.last_success_at !== null) {
        return;
      }
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
    throw new Error("the daemon never read the orchestrator");
  }

  /**
   * Ends the running turn of the scripted agent: the run the human's message queued is claimed and its next scripted
   * reply is the agent's last words, which the chat shows. The turn stays queued (the thinking state) until this is
   * called, so the spec decides when the reply lands.
   */
  async finishTurn(): Promise<void> {
    const run = await this.world?.claim();
    if (run === undefined || this.world === undefined) {
      throw new Error("the kitchen is not started");
    }
    await this.world.finish(run, { said: this.replies.shift() ?? "Done." });
  }

  private connection(): { url: string; token: string } {
    return JSON.parse(readFileSync(join(this.home, ".fogon", "fogond.json"), "utf8")) as {
      url: string;
      token: string;
    };
  }

  stop(): void {
    this.daemon.stop();
    this.orchestrator?.kill("SIGTERM");
    rmSync(this.home, { recursive: true, force: true });
  }
}

function factory(url: string): string {
  return `orchestrator:
  mode: remote
  url: ${url}
providers: [claude-code]
memory:
  repo: https://github.com/fogondev/project-memory
agent_profiles:
  - name: frontier
    provider: claude-code
    model: opus
projects:
  - name: fogon
    agent_profile: frontier
    repos:
      - url: https://github.com/fogondev/fogon
        home: true
`;
}

/** What an agent proposed for its memory and nobody has decided. */
export interface SeededProposal {
  text: string;
  ticket: string;
  /** Unix seconds. */
  at: number;
}

/**
 * A `fogond` with its orchestrator inside (local mode), the agent `reviewer` and proposals for its memory: the
 * proposals are on this machine, which is where the app reviews them (D146). The kitchen above is remote mode.
 */
export class LocalKitchen {
  readonly daemon: Daemon;
  private readonly home = mkdtempSync(join(tmpdir(), "fogon-e2e-local-"));

  constructor(private readonly proposals: SeededProposal[]) {
    mkdirSync(join(this.home, ".fogon"), { recursive: true });
    writeFileSync(join(this.home, ".fogon", "factory.yaml"), localFactory());
    this.daemon = new Daemon(this.home, { TZ: "UTC" }, ["--launcher", "none"]);
  }

  /** Starts the daemon, creates the agent and writes the proposals into the memory it opened. */
  async start(): Promise<void> {
    await this.daemon.start();
    let created = false;
    for (let waited = 0; waited < 30_000 && !created; waited += 200) {
      try {
        await this.daemon.request("POST", "/v1/agents", { name: "reviewer", template: "generic" });
        created = true;
      } catch {
        await new Promise((resolve) => setTimeout(resolve, 200));
      }
    }
    if (!created) {
      throw new Error("the local fogond never served its agents");
    }
    const db = join(this.home, ".fogon", "brasa", "memory.db");
    const quote = (text: string) => `'${text.replaceAll("'", "''")}'`;
    for (const proposal of this.proposals) {
      execFileSync(
        "sqlite3",
        [
          db,
          `INSERT INTO proposals (space, profile, agent, task, text, at) VALUES ('default/agents/reviewer', 'team', 'fogon', ${quote(proposal.ticket)}, ${quote(proposal.text)}, ${proposal.at})`,
        ],
        { stdio: "ignore" },
      );
    }
  }

  stop(): void {
    this.daemon.stop();
  }
}

function localFactory(): string {
  return `orchestrator:
  mode: local
  runtime:
    launcher: host
    max_concurrent: 1
providers: [claude-code]
agent_profiles:
  - name: frontier
    provider: claude-code
    model: opus
projects:
  - name: fogon
    agent_profile: frontier
    repos:
      - url: https://github.com/fogondev/fogon
        home: true
`;
}
