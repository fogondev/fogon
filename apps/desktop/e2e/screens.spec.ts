import { expect, type Locator, type Page, test } from "@playwright/test";
import { captureWidths } from "./captures.ts";
import { Daemon, type GithubWorld, Kitchen } from "./harness.ts";

// The screens harness of the design loop (odd/tasks/desktop-design-system.md, T1): every route of the app with
// realistic content from the real `fogond` and the Multica emulator, captured in both themes at three window widths
// into `e2e/screenshots/screens/<screen>-<theme>-<width>.png` (gitignored) for the design critique.

const THEMES = ["dark", "light"] as const;
/** Andrew's 32" ultrawide (2560), the reference boards' width (1440), the rail breakpoint (1100) and a narrow window. */
const WIDTHS = [2560, 1440, 1100, 820] as const;
const HEIGHT = 900;

const CHIEF = "00000000-0000-4000-8000-00000000000a";
const DEVELOPER = "00000000-0000-4000-8000-00000000000c";
const DEVOPS = "00000000-0000-4000-8000-00000000000d";
const QA = "00000000-0000-4000-8000-00000000000f";
const PROJECT = "00000000-0000-4000-8000-00000000001e";
const MINUTE = 60_000;
const HOUR = 60 * MINUTE;

const id = (n: number) => `00000000-0000-4000-8000-${n.toString(16).padStart(12, "0")}`;
const iso = (ms: number) => new Date(ms).toISOString().replace(/\.\d{3}Z$/, "Z");

/** Waits for the screen's own loading to end and the 150 ms transitions to settle, then captures it. */
async function capture(
  page: Page,
  screen: string,
  ready: () => Promise<void>,
  widths: readonly number[] = WIDTHS,
): Promise<void> {
  for (const theme of THEMES) {
    await page.emulateMedia({ colorScheme: theme });
    for (const width of captureWidths(widths)) {
      await page.setViewportSize({ width, height: HEIGHT });
      await ready();
      await expect(page.locator('[aria-busy="true"]')).toHaveCount(0, { timeout: 30_000 });
      // Keep the pointer off the content so no hover state is captured.
      await page.mouse.move(width - 1, HEIGHT - 1);
      await page.waitForTimeout(400);
      await page.screenshot({ path: `e2e/screenshots/screens/${screen}-${theme}-${width}.png` });
    }
  }
}

/**
 * The handmade brigade with a kitchen in service: every date moved to the last days (so Activity and Stats have
 * them), titled issues in the rail, on the burners, at the pass and done, two stations cooking with their last
 * actions, and linked pull requests on the issues at the pass.
 */
function serviceSeed(seed: Record<string, unknown>): void {
  const now = Date.now();
  // The emulator stamps what it writes (the chat replies) from its clock: start it now, not at its 2026-01-01 default.
  seed.clock = iso(now);
  const dates: number[] = [];
  const isDate = (value: unknown): value is string =>
    typeof value === "string" && /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z$/.test(value);
  const walk = (value: unknown, visit: (date: string) => string): unknown => {
    if (isDate(value)) {
      return visit(value);
    }
    if (Array.isArray(value)) {
      return value.map((item) => walk(item, visit));
    }
    if (value !== null && typeof value === "object") {
      return Object.fromEntries(Object.entries(value).map(([k, v]) => [k, walk(v, visit)]));
    }
    return value;
  };
  for (const key of ["issues", "task_runs", "timelines"]) {
    walk(seed[key], (date) => {
      dates.push(Date.parse(date));
      return date;
    });
  }
  const shift = now - 6 * HOUR - Math.max(...dates);
  for (const key of ["issues", "task_runs", "timelines"]) {
    seed[key] = walk(seed[key], (date) => iso(Date.parse(date) + shift));
  }

  const titles: Record<string, string> = {
    "FOGO-1": "Waitlist API with double opt-in",
    "FOGO-2": "Landing page hero and pricing copy",
    "FOGO-3": "Deploy pipeline for the devlog",
  };
  // The pass reads the issue's creator: the human filed every issue.
  const creator = { creator_type: "member", creator_id: id(1) };
  const issues = seed.issues as Array<Record<string, unknown>>;
  for (const issue of issues) {
    Object.assign(issue, creator, { title: titles[String(issue.identifier)] ?? null });
  }
  const more: Array<[number, string, string, number]> = [
    [4, "Rate-limit the waitlist endpoint", "todo", 30],
    [5, "Devlog RSS feed", "todo", 20],
    [6, "Privacy notice for the waitlist form", "todo", 3],
    [7, "QA the signup flow on Safari and Firefox", "integration", 2],
    [8, "Status badge in the README", "ready_for_human", 1],
    [9, "Move DNS to the new provider", "blocked", 48],
  ];
  for (const [n, title, status, hoursAgo] of more) {
    issues.push({
      ...creator,
      id: id(0x100 + n),
      identifier: `FOGO-${n}`,
      project_id: PROJECT,
      title,
      status,
      created_at: iso(now - (hoursAgo + 24) * HOUR),
      updated_at: iso(now - hoursAgo * HOUR),
      last_activity_at: iso(now - hoursAgo * HOUR),
    });
  }

  const usage = (output: number) => [
    {
      provider: "claude",
      model: "claude-sonnet-5-5",
      input_tokens: 400,
      output_tokens: output,
      cache_read_tokens: output * 30,
      cache_write_tokens: output * 2,
    },
  ];
  const runs = seed.task_runs as Record<string, Array<Record<string, unknown>>>;
  const devRun = id(0x210);
  const qaRun = id(0x211);
  runs[id(0x102)] = [
    ...(runs[id(0x102)] ?? []),
    {
      id: devRun,
      issue_id: id(0x102),
      agent_id: DEVELOPER,
      status: "running",
      created_at: iso(now - 40 * 60_000),
      started_at: iso(now - 40 * 60_000),
      completed_at: null,
      work_dir: "/work/fogon/FOGO-2",
      usage: usage(14_000),
    },
  ];
  runs[id(0x107)] = [
    {
      id: qaRun,
      issue_id: id(0x107),
      agent_id: QA,
      status: "running",
      created_at: iso(now - 12 * 60_000),
      started_at: iso(now - 12 * 60_000),
      completed_at: null,
      work_dir: "/work/fogon/FOGO-7",
      usage: usage(3_000),
    },
  ];
  runs[id(0x108)] = [
    {
      id: id(0x212),
      issue_id: id(0x108),
      agent_id: DEVOPS,
      status: "completed",
      created_at: iso(now - 3 * HOUR),
      started_at: iso(now - 3 * HOUR),
      completed_at: iso(now - 2 * HOUR),
      usage: usage(9_000),
    },
  ];
  runs[id(0x109)] = [
    {
      id: id(0x213),
      issue_id: id(0x109),
      agent_id: DEVOPS,
      status: "failed",
      created_at: iso(now - 50 * HOUR),
      started_at: iso(now - 50 * HOUR),
      completed_at: iso(now - 49 * HOUR),
      usage: usage(2_000),
    },
  ];

  // Each action a few minutes after the previous one, the last one 2 minutes ago: the station page shows when.
  const tool = (run: string, seq: number, name: string, input: Record<string, unknown>) => ({
    task_id: run,
    seq,
    created_at: iso(now - (12 - 2 * seq) * MINUTE),
    type: "tool_use",
    call_id: `c${seq}`,
    tool: name,
    input,
    content: "",
  });
  seed.task_messages = {
    [devRun]: [
      tool(devRun, 1, "Read", { file_path: "/work/fogon/FOGO-2/site/src/pages/index.astro" }),
      tool(devRun, 2, "Grep", { pattern: "pricing" }),
      tool(devRun, 3, "Edit", { file_path: "/work/fogon/FOGO-2/site/src/components/Hero.astro" }),
      tool(devRun, 4, "Bash", { command: "pnpm --filter site test" }),
      tool(devRun, 5, "Edit", {
        file_path: "/work/fogon/FOGO-2/site/src/components/Pricing.astro",
      }),
    ],
    [qaRun]: [
      tool(qaRun, 1, "Read", { file_path: "/work/fogon/FOGO-7/e2e/signup.spec.ts" }),
      tool(qaRun, 2, "Bash", { command: "pnpm exec playwright test signup --project=webkit" }),
    ],
  };
  const pr = (number: number, state: string) => ({
    provider: "github",
    repo_owner: "fogondev",
    repo_name: "fogon",
    number,
    state,
    html_url: `https://github.com/fogondev/fogon/pull/${number}`,
  });
  seed.pull_requests = {
    [id(0x101)]: [pr(41, "open"), pr(42, "open")],
    [id(0x108)]: [pr(44, "open")],
  };
}

/**
 * The states a capture at rest misses (critique round 2, T11): hover, keyboard focus, loading, an open picker or
 * dialog. Each is one still in `e2e/screenshots/states/<name>-<theme>-<width>.png` (gitignored).
 */
async function still(page: Page, name: string, theme: string, width: number): Promise<void> {
  await page.waitForTimeout(300);
  await page.screenshot({ path: `e2e/screenshots/states/${name}-${theme}-${width}.png` });
}

/** Focus by keyboard, so `:focus-visible` matches as it does for a human who tabs: in, out and back in. */
async function tabTo(page: Page, target: Locator): Promise<void> {
  await target.focus();
  await page.keyboard.press("Shift+Tab");
  await page.keyboard.press("Tab");
}

/** fogond's answers for the lists held back, so every screen shows its loading shape. */
const SLOW_READS = /\/v1\/(service|activity|stats)(\?|$)/;

async function captureStates(page: Page): Promise<void> {
  for (const theme of THEMES) {
    await page.emulateMedia({ colorScheme: theme });
    await page.setViewportSize({ width: 1440, height: HEIGHT });

    // A row under the pointer, and a row and a filter reached by keyboard.
    await page.goto("/service");
    const rail = page.getByRole("list", { name: "The rail" });
    await expect(rail.getByText("FOGO-4")).toBeVisible({ timeout: 30_000 });
    await rail.getByText("FOGO-5").hover();
    await still(page, "service-hover", theme, 1440);
    await page.mouse.move(1439, HEIGHT - 1);
    await tabTo(page, rail.getByRole("button").first());
    await still(page, "service-focus", theme, 1440);

    await page.goto("/activity");
    await expect(page.getByRole("table", { name: "Runs" })).toBeVisible({ timeout: 30_000 });
    await expect(page.locator('[aria-busy="true"]')).toHaveCount(0, { timeout: 30_000 });
    await tabTo(page, page.getByRole("button", { name: /^Dates:/ }));
    await still(page, "activity-focus", theme, 1440);
    await page.getByRole("button", { name: /^Dates:/ }).click();
    await expect(page.getByRole("grid")).toBeVisible();
    await still(page, "activity-dates", theme, 1440);
    await page.keyboard.press("Escape");

    // The rail at 820: a nav link reached by keyboard, and the sidebar opened over a real page.
    await page.setViewportSize({ width: 820, height: HEIGHT });
    await page.goto("/service");
    await expect(page.getByRole("list", { name: "The rail" }).getByText("FOGO-4")).toBeVisible({
      timeout: 30_000,
    });
    await tabTo(
      page,
      page.getByRole("navigation", { name: "Kitchen" }).getByRole("link", { name: "Activity" }),
    );
    await still(page, "rail-focus", theme, 820);
    await page.getByRole("button", { name: "Expand sidebar" }).click();
    await page.mouse.move(819, HEIGHT - 1);
    await still(page, "overlay", theme, 820);
    await page.keyboard.press("Escape");

    // Loading: the lists held back, captured while they wait.
    await page.route(SLOW_READS, async (route) => {
      await new Promise((resolve) => setTimeout(resolve, 20_000));
      await route.continue().catch(() => undefined);
    });
    for (const [screen, path] of [
      ["service", "/service"],
      ["activity", "/activity"],
    ] as const) {
      for (const width of captureWidths([1440, 820] as const)) {
        await page.setViewportSize({ width, height: HEIGHT });
        await page.goto(path);
        await expect(page.locator('[aria-busy="true"]').first()).toBeVisible({ timeout: 10_000 });
        await page.mouse.move(width - 1, HEIGHT - 1);
        await still(page, `${screen}-loading`, theme, width);
      }
    }
    await page.unrouteAll({ behavior: "ignoreErrors" });

    // fogond answers, but the orchestrator behind it does not: the service board's error, worded, with its retry.
    await page.route(/\/v1\/service(\?|$)/, (route) =>
      route.fulfill({
        status: 502,
        json: { error: { code: "orchestrator_unavailable", message: "Multica did not answer" } },
      }),
    );
    for (const width of captureWidths([1440, 820] as const)) {
      await page.setViewportSize({ width, height: HEIGHT });
      await page.goto("/service");
      await expect(page.getByText("Multica did not answer").first()).toBeVisible({
        timeout: 30_000,
      });
      await page.mouse.move(width - 1, HEIGHT - 1);
      await still(page, "service-error", theme, width);
    }
    await page.unrouteAll({ behavior: "ignoreErrors" });

    // An empty kitchen: nothing on the rail, nothing at the pass, every burner off (the real answer, emptied).
    await page.route(/\/v1\/service(\?|$)/, async (route) => {
      const real = await route.fetch();
      const body = (await real.json()) as Record<string, unknown>;
      const burners = (body.burners as Array<Record<string, unknown>>).map((burner) => ({
        ...burner,
        state: "idle",
        issue: null,
        on_burner_seconds: null,
      }));
      await route.fulfill({ json: { ...body, rail: [], pass: [], burners } });
    });
    for (const width of captureWidths([2560, 1440, 820] as const)) {
      await page.setViewportSize({ width, height: HEIGHT });
      await page.goto("/service");
      await expect(page.getByText("Nothing is waiting at the pass")).toBeVisible({
        timeout: 30_000,
      });
      await page.mouse.move(width - 1, HEIGHT - 1);
      await still(page, "service-empty", theme, width);
    }
    await page.unrouteAll({ behavior: "ignoreErrors" });
  }
}

test("captures the welcome screen in setup mode", async ({ page }) => {
  const daemon = new Daemon();
  try {
    await daemon.start();
    await daemon.provideTo(page);
    await page.goto("/welcome");
    await capture(page, "welcome-setup", async () => {
      await expect(page.getByText("Fogón has no kitchen set up yet")).toBeVisible();
    });
  } finally {
    daemon.stop();
  }
});

test("captures the welcome screen without a running fogond", async ({ page }) => {
  // A daemon that never starts: the connection provider answers `not_running`.
  const daemon = new Daemon();
  try {
    await daemon.provideTo(page);
    await page.goto("/welcome");
    await capture(page, "welcome-offline", async () => {
      await expect(page.getByRole("main")).toBeVisible();
    });
  } finally {
    daemon.stop();
  }
});

test("captures the chat home with no projects", async ({ page }) => {
  const kitchen = new Kitchen([]);
  try {
    await kitchen.start();
    await kitchen.daemon.provideTo(page);
    // The seeded kitchen always has the project `fogon` (and `/chat` then opens its chat); the first-run state with
    // no project is the daemon's list answered empty.
    await page.route("**/v1/projects", (route) =>
      route.fulfill({ json: { projects: [], warnings: [] } }),
    );
    await page.goto("/chat");
    await capture(page, "chat-home", async () => {
      await expect(page.getByText("No projects yet")).toBeVisible();
    });
  } finally {
    kitchen.stop();
  }
});

test("captures every screen of a kitchen in service", async ({ page }) => {
  test.setTimeout(300_000);
  const replies = [
    "Hola Andrew. FOGO-2 is on the developer's burner: the hero is done and the pricing section is next.",
    "Done: FOGO-8 is at the pass with its pull request. The checks are green; it is yours to merge or send back.",
  ];
  const kitchen = new Kitchen(replies, {}, serviceSeed);
  try {
    await kitchen.start();
    await kitchen.daemon.provideTo(page);
    await page.setViewportSize({ width: 1440, height: HEIGHT });

    // Chat: two exchanges with the agent after its note with a card.
    await page.goto("/chat/fogon");
    await page.getByRole("button", { name: "Start the conversation" }).click();
    const thread = page.getByRole("list", { name: "Conversation" });
    await kitchen.waitForFirstPoll();
    for (const [at, text] of ["How is the landing going?", "And the badge?"].entries()) {
      await page.getByLabel("Message").fill(text);
      await page.getByRole("button", { name: "Send" }).click();
      await expect(thread.getByText(text)).toBeVisible();
      await kitchen.finishTurn();
      await expect(thread.getByText(replies[at] ?? "")).toBeVisible({ timeout: 30_000 });
    }
    await capture(page, "chat", async () => {
      await expect(thread.getByText(replies[1] ?? "")).toBeVisible();
    });

    await page.goto("/service");
    await capture(page, "service", async () => {
      await expect(page.getByRole("list", { name: "The rail" }).getByText("FOGO-4")).toBeVisible({
        timeout: 30_000,
      });
    });

    await page.goto("/service?issue=FOGO-2");
    await capture(page, "service-issue", async () => {
      await expect(page.getByRole("region", { name: "FOGO-2" })).toBeVisible({ timeout: 30_000 });
    });

    // This kitchen's `gh` is signed out: the pass says GitHub is not available (the pass with pull requests has its
    // own kitchen below).
    await page.goto("/pass/FOGO-1");
    await capture(page, "pass-offline", async () => {
      await expect(page.getByText("FOGO-1").first()).toBeVisible({ timeout: 30_000 });
    });

    await page.goto("/activity");
    await capture(page, "activity", async () => {
      await expect(page.getByRole("heading", { name: "Activity" })).toBeVisible();
      await expect(page.getByRole("region", { name: "Stats" })).toBeVisible();
    });

    await captureStates(page);
  } finally {
    kitchen.stop();
  }
});

/** The commit the gates approved on FOGO-1: PR #41 is still at it; PR #42 moved after the checks. */
const CHECKED = "9c41e0b7d2f86a35c1e4b09d7a62f38e15c0d4a2";
const MOVED = "e73b5a90c18d42f6b3a07e5d91c26f84ab03d7e1";
const EARLIER = "2b7d90e4c15a3f68d0b1e7c49a25f36d81e0c7b5";

/** A pull request description with the `criteria` block the final check reads (D102). */
const criteria = (block: string) => `Done.\n\n\`\`\`criteria\n${block}\n\`\`\`\n`;

/** GitHub as the `gh` stand-in serves it: FOGO-1's two pull requests, one approved and green, one still running CI. */
const FOGO1_GITHUB: GithubWorld = {
  pulls: [
    {
      repo: "fogondev/fogon",
      number: 41,
      title: "Waitlist API: double opt-in endpoint",
      head: CHECKED,
      checks: [
        { name: "test", status: "completed", conclusion: "success" },
        { name: "lint", status: "completed", conclusion: "success" },
      ],
      reviews: ["APPROVED"],
      mergeable: true,
      description: criteria("- ac: AC1\n  check: test\n- ac: AC2\n  check: lint"),
    },
    {
      repo: "fogondev/fogon",
      number: 42,
      title: "Confirmation email template and copy",
      head: MOVED,
      checks: [
        { name: "test", status: "in_progress", conclusion: null },
        { name: "lint", status: "completed", conclusion: "success" },
      ],
      mergeable: true,
      description: criteria(
        "- ac: AC1\n  check: test\n- ac: AC2\n  not_run: the copy is read by a person",
      ),
    },
  ],
  comparisons: [
    {
      repo: "fogondev/fogon",
      base: CHECKED,
      head: MOVED,
      status: "ahead",
      files: ["api/src/waitlist/confirm.ts", "api/templates/confirm-email.html"],
    },
  ],
};

/** A verdict of a gate station on FOGO-1, as the station posts it on the issue. */
function verdict(
  n: number,
  author: string,
  gate: string,
  result: string,
  head: string,
  minutesAgo: number,
) {
  const body = [
    "```yaml",
    "fogon: verdict",
    `task: FOGO-1`,
    `gate: ${gate}`,
    `result: ${result}`,
    `head: ${head}`,
    "```",
    result === "approved" ? "Checked; it holds." : "Sent back with notes.",
  ].join("\n");
  return {
    id: id(0xc100 + n),
    issue_id: id(0x101),
    author_type: "agent",
    author_id: author,
    content: body,
    created_at: iso(Date.now() - minutesAgo * 60_000),
  };
}

test("captures the pass with pull requests and checks", async ({ page }) => {
  test.setTimeout(180_000);
  const comments = {
    [id(0x101)]: [
      verdict(1, DEVOPS, "integration", "approved", CHECKED, 190),
      verdict(2, QA, "qa_review", "rejected", EARLIER, 300),
      verdict(3, QA, "qa_review", "approved", CHECKED, 120),
    ],
  };
  const kitchen = new Kitchen([], comments, serviceSeed, {
    github: FOGO1_GITHUB,
  });
  try {
    await kitchen.start();
    await kitchen.daemon.provideTo(page);
    await page.setViewportSize({ width: 1440, height: HEIGHT });
    await page.goto("/pass/FOGO-1");
    const prs = page.getByRole("list", { name: "Pull requests" });
    await expect(prs.getByText("Waitlist API: double opt-in endpoint")).toBeVisible({
      timeout: 30_000,
    });
    await expect(prs.getByText("Confirmation email template and copy")).toBeVisible();
    expect(kitchen.ghCalls()).toContain("auth status --hostname github.com");
    // The final check (D102): one verdict per open pull request, read through the same `gh`.
    const green = page.getByRole("listitem", { name: "Final check of fogondev/fogon #41" });
    const running = page.getByRole("listitem", { name: "Final check of fogondev/fogon #42" });
    await expect(green.getByText("Check passed")).toBeVisible({ timeout: 30_000 });
    await expect(green.getByRole("link", { name: /Merge on GitHub/ })).toBeVisible();
    await expect(running.getByText("Check running")).toBeVisible();
    await expect(running.getByText("check test is running")).toBeVisible();
    await expect(running.getByText("You confirm")).toBeVisible();
    await capture(page, "pass", async () => {
      await expect(prs.getByText("Waitlist API: double opt-in endpoint")).toBeVisible();
      await expect(green.getByText("Check passed")).toBeVisible();
    });

    // The decision's dialog, open: only opened and closed, nothing is sent.
    for (const theme of THEMES) {
      await page.emulateMedia({ colorScheme: theme });
      // Both widths always: at 820 the buttons are the pinned bar's, a different path from the aside's.
      for (const width of [1440, 820] as const) {
        await page.setViewportSize({ width, height: HEIGHT });
        for (const [name, button] of [["pass-merge", "Merge"]] as const) {
          await page
            .getByRole("region", { name: "Decision" })
            .getByRole("button", { name: button })
            .click();
          await expect(page.getByRole("dialog")).toBeVisible();
          await page.mouse.move(width - 1, HEIGHT - 1);
          await still(page, name, theme, width);
          await page.keyboard.press("Escape");
          await expect(page.getByRole("dialog")).toBeHidden();
        }
      }
    }
  } finally {
    kitchen.stop();
  }
});

test("shows the problems the agents reported on Service and resolves one", async ({ page }) => {
  test.setTimeout(180_000);
  const kitchen = new Kitchen([], {}, serviceSeed);
  try {
    await kitchen.start();
    await kitchen.daemon.provideTo(page);
    await page.setViewportSize({ width: 1440, height: HEIGHT });
    await page.goto("/service");
    await expect(page.getByRole("list", { name: "The rail" }).getByText("FOGO-4")).toBeVisible({
      timeout: 30_000,
    });
    await expect(page.getByRole("list", { name: "Problems" })).toHaveCount(0);

    kitchen.reportProblem("credential", "GitHub token rejected by gh", 3);
    kitchen.reportProblem("missing_file", "The .env the tests read is missing");
    const problems = page.getByRole("list", { name: "Problems" });
    await expect(problems.getByText("GitHub token rejected by gh")).toBeVisible({
      timeout: 30_000,
    });
    await expect(problems.getByText("reported 3 times")).toBeVisible();
    await expect(
      page.getByRole("navigation", { name: "Kitchen" }).getByText(/2 open problems/),
    ).toBeAttached();
    await capture(page, "service-problems", async () => {
      await expect(problems.getByText("The .env the tests read is missing")).toBeVisible();
    });

    await page.getByRole("button", { name: /Resolve: GitHub token rejected/ }).click();
    await expect(problems.getByText("GitHub token rejected by gh")).toHaveCount(0);
    await expect(problems.getByText("The .env the tests read is missing")).toBeVisible();
  } finally {
    kitchen.stop();
  }
});
