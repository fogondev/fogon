import { expect, type Locator, type Page, test } from "@playwright/test";
import { captureWidths } from "./captures.ts";
import { message, mockConversation, proposal } from "./conversations.ts";
import { Daemon, type GithubWorld, Kitchen, LocalKitchen, type World } from "./harness.ts";
import { mockSecrets } from "./secrets.ts";

// The screens harness of the design loop (odd/tasks/desktop-design-system.md, T1): every route of the app with
// realistic content from the real `fogond` and the orchestrator, captured in both themes at three window widths
// into `e2e/screenshots/screens/<screen>-<theme>-<width>.png` (gitignored) for the design critique.

const THEMES = ["dark", "light"] as const;
/** Andrew's 32" ultrawide (2560), the reference boards' width (1440), the rail breakpoint (1100) and a narrow window. */
const WIDTHS = [2560, 1440, 1100, 820] as const;
const HEIGHT = 900;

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
 * A kitchen in service on a real orchestrator: tickets in the rail, on the burner, at the pass and done, with the
 * actions of the run on the burner and the pull requests of the tickets at the pass.
 */
async function serviceSeed(world: World): Promise<void> {
  // Runs open at the same time while the seed is written; fogond puts the project back to one at a time.
  await world.api("PUT", "/v1/projects/fogon", {
    name: "fogon",
    key_prefix: "FOGO",
    max_concurrent_runs: 6,
    profile: { provider: "claude-code" },
  });
  const pr = (number: number) => `https://github.com/fogondev/fogon/pull/${number}`;
  await world.ticket("fogon", "Waitlist API with double opt-in", {
    said: "The endpoint and its tests are in; two pull requests are open.",
    tools: ["Read", "Edit", "Bash: pnpm test"],
    pullRequests: [pr(41), pr(42)],
    output: 12_000,
  });
  await world.ticket("fogon", "Landing page hero and pricing copy", {
    tools: ["Read", "Grep", "Edit", "Bash: pnpm --filter site test", "Edit"],
    ends: "running",
    output: 14_000,
  });
  await world.ticket("fogon", "Deploy pipeline for the devlog", {
    said: "The pipeline deploys on every merge to develop.",
    ends: "done",
    output: 9_000,
  });
  await world.ticket("fogon", "Status badge in the README", {
    said: "The badge is in the README; the checks are green.",
    pullRequests: [pr(44)],
    output: 6_000,
  });
  await world.ticket("fogon", "Move DNS to the new provider", {
    said: "The new provider needs a credential the agent does not have.",
    ends: "blocked",
    output: 2_000,
  });
}

/** Tickets waiting for the agent. They are filed after the chat's turn so the agent's queue reaches the chat first. */
async function queueTodos(world: World): Promise<void> {
  for (const title of [
    "Rate-limit the waitlist endpoint",
    "Devlog RSS feed",
    "Privacy notice for the waitlist form",
  ]) {
    await world.waiting("fogon", title);
  }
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
    await expect(rail.getByText("FOGO-7")).toBeVisible({ timeout: 30_000 });
    await rail.getByText("FOGO-8").hover();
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
    await expect(page.getByRole("list", { name: "The rail" }).getByText("FOGO-7")).toBeVisible({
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
        json: {
          error: { code: "orchestrator_unavailable", message: "The orchestrator did not answer" },
        },
      }),
    );
    for (const width of captureWidths([1440, 820] as const)) {
      await page.setViewportSize({ width, height: HEIGHT });
      await page.goto("/service");
      await expect(page.getByText("The orchestrator did not answer").first()).toBeVisible({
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

test("captures the sidebar with two workspaces and switches to the empty one", async ({ page }) => {
  test.setTimeout(180_000);
  // The orchestrator has a second workspace, `acme`, with no project of this factory in it: the selector shows up.
  const kitchen = new Kitchen([], async (world) => {
    await world.api("POST", "/v1/workspaces", { name: "acme" });
  });
  try {
    await kitchen.start();
    await kitchen.daemon.provideTo(page);
    await page.setViewportSize({ width: 1440, height: HEIGHT });
    await page.goto("/chat/fogon");
    const workspace = page.getByRole("combobox", { name: "Workspace" });
    await expect(workspace).toBeVisible({ timeout: 30_000 });
    await expect(workspace).toContainText("default");
    const projects = page.getByRole("navigation", { name: "Projects" });
    await expect(projects.getByRole("link", { name: /fogon/ })).toBeVisible();
    await capture(page, "sidebar-workspaces", async () => {
      // On the rail (below 1100 px) there is no room for the selector: it comes back with the expanded sidebar.
      await expect(projects.getByRole("link", { name: /fogon/ })).toBeVisible();
    });

    await page.setViewportSize({ width: 1440, height: HEIGHT });
    await workspace.click();
    await page.getByRole("option", { name: "acme" }).click();
    await expect(page.getByText("No projects yet")).toBeVisible();
    await expect(projects.getByRole("link", { name: /fogon/ })).toHaveCount(0);
  } finally {
    kitchen.stop();
  }
});

test("captures every screen of a kitchen in service", async ({ page }) => {
  test.setTimeout(300_000);
  const kitchen = new Kitchen([], serviceSeed);
  try {
    await kitchen.start();
    await kitchen.daemon.provideTo(page);
    await page.setViewportSize({ width: 1440, height: HEIGHT });

    // Chat: a conversation with the agent that ends in a ticket proposal waiting for the person, then the same
    // conversation once it spent its budget and the proposal was confirmed.
    const minutes = (ago: number) => new Date(Date.now() - ago * 60_000);
    const state = {
      messages: [
        message(1, "human", "How is the landing going?", minutes(30)),
        message(
          2,
          "agent",
          "FOGO-2 is on the burner: the hero is done and the pricing section is next.",
          minutes(29),
        ),
        message(
          3,
          "human",
          "The sync gives up on the first error. Can you do something?",
          minutes(5),
        ),
        message(4, "agent", "Yes. I wrote it up as a ticket: confirm it and I start.", minutes(4)),
      ],
      proposals: [proposal()],
      spent: 74_000,
      budget: 200_000,
    };
    await mockConversation(page, state);
    await page.goto("/chat/fogon");
    const thread = page.getByRole("list", { name: "Conversation" });
    await capture(page, "chat", async () => {
      await expect(thread.getByText("Yes. I wrote it up as a ticket")).toBeVisible();
      await expect(page.getByRole("button", { name: "Confirm" })).toBeVisible();
    });
    state.proposals = [
      proposal({ status: "confirmed", tickets: [{ project: "fogon", key: "FOGO-9" }] }),
    ];
    state.spent = 200_000;
    await page.goto("/chat/fogon");
    await capture(page, "chat-budget", async () => {
      await expect(page.getByRole("link", { name: "FOGO-9" })).toBeVisible();
      await expect(page.getByLabel("Message")).toBeDisabled();
    });

    await queueTodos(kitchen.orchestratorWorld);
    await page.goto("/service");
    await capture(page, "service", async () => {
      await expect(page.getByRole("list", { name: "The rail" }).getByText("FOGO-7")).toBeVisible({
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

/**
 * A workspace with three agents besides the one the project came with: a reviewer that talks and has limits, an
 * architect, and a plain one from the generic template. The first two work on the project `fogon`.
 */
async function agentsSeed(world: World): Promise<void> {
  await world.api("POST", "/v1/agents", {
    name: "reviewer",
    template: "generic",
    instructions:
      "You review pull requests. Read the diff and the ticket, say what to change and why, and approve only what meets the criteria.\n\nNever merge: merging is the human's decision.",
    skills: ["qa", "security"],
    profile: { provider: "claude-code", model: "opus", effort: "high" },
    max_parallel_runs: 2,
    talk: { enabled: true },
    sandbox: { image: "fogon-sandbox:gpu" },
    guardrails: { network: { allow: ["registry.example.com", "*.cdn.example.org"] } },
    mcp_servers: [
      {
        name: "acme",
        transport: "stdio",
        command: "npx",
        args: ["-y", "@acme/mcp"],
        install: "npm i -g @acme/mcp",
        secrets: ["ACME_TOKEN"],
        tools: ["search", "read-page"],
      },
      {
        name: "docs",
        transport: "http",
        url: "https://docs.example.com/mcp",
        tools: ["read"],
      },
    ],
  });
  await world.api("POST", "/v1/agents", {
    name: "architect",
    template: "generic",
    skills: ["architecture"],
    profile: { provider: "claude-code", model: "sonnet" },
  });
  await world.api("POST", "/v1/agents", { name: "docs-writer", template: "generic" });
  await world.api("PUT", "/v1/projects/fogon/agents/reviewer");
  await world.api("PUT", "/v1/projects/fogon/agents/architect");
}

test("captures the agents screen, its create dialog and edit panel, and the project's agents", async ({
  page,
}) => {
  test.setTimeout(300_000);
  const kitchen = new Kitchen([], agentsSeed);
  try {
    await kitchen.start();
    await kitchen.daemon.provideTo(page);
    await page.setViewportSize({ width: 1440, height: HEIGHT });

    const table = page.getByRole("table", { name: "Agents" });
    await page.goto("/agents");
    await expect(table.getByText("docs-writer")).toBeVisible({ timeout: 30_000 });
    await capture(page, "agents", async () => {
      await expect(table.getByText("reviewer")).toBeVisible();
      await expect(table.getByText("claude-code · opus")).toBeVisible();
    });

    // The edit panel: beside the list from 1100 px, over it below.
    await page.goto("/agents/reviewer");
    const panel = page.getByRole("region", { name: "reviewer" });
    await capture(page, "agents-edit", async () => {
      await expect(panel.getByLabel("Instructions")).toBeVisible({ timeout: 30_000 });
      await expect(panel.getByLabel("Skills")).toHaveValue("qa, security");
      await expect(panel.getByLabel("Sandbox image")).toHaveValue("fogon-sandbox:gpu");
      await expect(panel.getByLabel("Allowed hosts")).toHaveValue(
        "*.cdn.example.org, registry.example.com",
      );
      const servers = panel.getByRole("list", { name: "MCP servers" });
      await expect(servers.getByText("Always on")).toBeVisible();
      await expect(servers.getByText("stdio npx -y @acme/mcp")).toBeVisible();
      await expect(servers.getByText("http https://docs.example.com/mcp")).toBeVisible();
    });
    // The same panel scrolled to its MCP servers, below the fold at every width.
    await capture(page, "agents-mcp", async () => {
      const servers = panel.getByRole("list", { name: "MCP servers" });
      // A resize re-renders the panel: retry until the list stays put in view.
      await expect(async () => {
        await servers.evaluate((list) => list.scrollIntoView({ block: "center" }));
        await expect(servers.getByText("stdio npx -y @acme/mcp")).toBeInViewport();
      }).toPass({ timeout: 30_000 });
    });

    // The create dialog, open on the generic template.
    await page.goto("/agents");
    await expect(table.getByText("docs-writer")).toBeVisible({ timeout: 30_000 });
    await capture(page, "agents-create", async () => {
      const dialog = page.getByRole("dialog", { name: "New agent" });
      if (!(await dialog.isVisible())) {
        await page.getByRole("button", { name: "New agent" }).click();
      }
      await expect(dialog.getByRole("combobox", { name: "Template" })).toContainText("generic");
      await dialog.getByLabel("Name").fill("release-notes");
    });
    await page.keyboard.press("Escape");

    // The project's settings: which agents work on it, and its default.
    await page.goto("/projects/fogon");
    const rows = page.getByRole("list", { name: "Agents of the project" });
    await capture(page, "project-agents", async () => {
      await expect(rows.getByText("reviewer")).toBeVisible({ timeout: 30_000 });
      await expect(rows.getByText("docs-writer")).toBeVisible();
    });
  } finally {
    kitchen.stop();
  }
});

test("captures the secrets screen with a pending secret and its set form (S6)", async ({
  page,
}) => {
  test.setTimeout(300_000);
  const kitchen = new Kitchen([], agentsSeed);
  try {
    await kitchen.start();
    await kitchen.daemon.provideTo(page);
    await page.setViewportSize({ width: 1440, height: HEIGHT });
    const hours = (ago: number) => new Date(Date.now() - ago * 3_600_000).toISOString();
    await mockSecrets(page, {
      runtimes: [
        { name: "mac-mini", online: true, has_key: true },
        { name: "vps-eu", online: true, has_key: true },
        { name: "laptop", online: false, has_key: false },
      ],
      secrets: [
        {
          scope: "project:fogon",
          name: "DEPLOY_TOKEN",
          runtimes: ["mac-mini"],
          updated_at: hours(30),
        },
        {
          scope: "project:fogon",
          name: "SENTRY_DSN",
          runtimes: ["mac-mini", "vps-eu"],
          updated_at: hours(70),
        },
        {
          scope: "agent:reviewer",
          name: "GH_TOKEN",
          runtimes: ["mac-mini", "vps-eu"],
          updated_at: hours(5),
        },
      ],
    });
    const table = page.getByRole("table", { name: "Secrets" });
    await page.goto("/secrets");
    await capture(page, "secrets", async () => {
      await expect(table.getByText("DEPLOY_TOKEN")).toBeVisible({ timeout: 30_000 });
      await expect(table.getByText("Pending for vps-eu")).toBeVisible();
    });

    // The form: a masked value and the runtimes that can open it.
    await capture(page, "secrets-new", async () => {
      const dialog = page.getByRole("dialog", { name: "New secret" });
      if (!(await dialog.isVisible())) {
        await page.getByRole("button", { name: "New secret" }).click();
      }
      await dialog.getByLabel("Name").fill("STRIPE_KEY");
      await dialog.getByLabel("Value").fill("not-a-real-secret");
      await expect(dialog.getByRole("checkbox", { name: /mac-mini/ })).toBeChecked();
    });
  } finally {
    kitchen.stop();
  }
});

test("captures the agent's memory proposals waiting for a person (D146)", async ({ page }) => {
  test.setTimeout(300_000);
  const now = Math.floor(Date.now() / 1000);
  const kitchen = new LocalKitchen([
    {
      text: "Check the migration plan before reviewing anything else in a schema change.",
      ticket: "FOGO-12",
      at: now - 3_600,
    },
    {
      text: "Ask for the rollback plan on every migration, and say so in the first comment.",
      ticket: "FOGO-15",
      at: now - 900,
    },
    { text: "Prefer short commit messages.", ticket: "FOGO-15", at: now - 600 },
  ]);
  try {
    await kitchen.start();
    await kitchen.daemon.provideTo(page);
    await page.setViewportSize({ width: 1440, height: HEIGHT });
    await page.goto("/agents/reviewer");
    const panel = page.getByRole("region", { name: "reviewer" });
    await capture(page, "agents-memory", async () => {
      const proposals = panel.getByRole("list", { name: "Memory proposals" });
      await expect(proposals.getByText("Prefer short commit messages.")).toBeVisible({
        timeout: 30_000,
      });
    });
  } finally {
    kitchen.stop();
  }
});

/** The commit the gates approved on FOGO-1: PR #41 is still at it; PR #42 moved after the checks. */
const CHECKED = "9c41e0b7d2f86a35c1e4b09d7a62f38e15c0d4a2";
const MOVED = "e73b5a90c18d42f6b3a07e5d91c26f84ab03d7e1";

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

test("captures the pass with pull requests and checks", async ({ page }) => {
  test.setTimeout(180_000);
  const kitchen = new Kitchen([], serviceSeed, {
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
  const kitchen = new Kitchen([], serviceSeed);
  try {
    await kitchen.start();
    await kitchen.daemon.provideTo(page);
    await queueTodos(kitchen.orchestratorWorld);
    await page.setViewportSize({ width: 1440, height: HEIGHT });
    await page.goto("/service");
    await expect(page.getByRole("list", { name: "The rail" }).getByText("FOGO-6")).toBeVisible({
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
