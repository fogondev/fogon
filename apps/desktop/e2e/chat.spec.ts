import { expect, test } from "@playwright/test";
import { captureWidths } from "./captures.ts";
import { Daemon, Kitchen } from "./harness.ts";

test("in setup mode the chat route sends the human to setup and asks for no chat data (AC28)", async ({
  page,
}) => {
  const daemon = new Daemon();
  try {
    await daemon.start();
    await daemon.provideTo(page);
    const chatRequests: string[] = [];
    page.on("request", (request) => {
      if (new URL(request.url()).pathname.startsWith("/v1/chat")) {
        chatRequests.push(request.url());
      }
    });
    await page.goto("/chat/fogon");
    await expect(page.getByText("Fogón has no kitchen set up yet")).toBeVisible();
    expect(new URL(page.url()).pathname).toBe("/welcome");
    expect(chatRequests).toEqual([]);
  } finally {
    daemon.stop();
  }
});

test("a message sent in the chat gets the scripted Chief of Staff reply without a reload (AC35)", async ({
  page,
}) => {
  const reply = "Hola, soy el Chief of Staff. Ya estoy en eso.";
  const kitchen = new Kitchen([reply]);
  try {
    await kitchen.start();
    await kitchen.daemon.provideTo(page);
    await page.goto("/chat/fogon");
    await page.getByRole("button", { name: "Start the conversation" }).click();
    const thread = page.getByRole("list", { name: "Conversation" });
    await expect(page.getByText("Say hello to your Chief of Staff")).toBeVisible();
    // The daemon's poller takes its baseline of the new session before the human writes (as in a real session).
    await kitchen.waitForFirstPoll();

    await page.getByLabel("Message").fill("hola Chief");
    await page.getByRole("button", { name: "Send" }).click();
    await expect(thread.getByText("hola Chief")).toBeVisible();
    await expect(page.getByRole("status").getByText("Chief of Staff is thinking…")).toBeVisible();

    await kitchen.finishTurn();
    // No `page.reload()` or `page.goto()` after the send: the reply arrives over the stream.
    await expect(thread.getByText(reply)).toBeVisible({ timeout: 30_000 });
    await expect(page.getByText("Chief of Staff is thinking…")).toBeHidden();
  } finally {
    kitchen.stop();
  }
});

test("a note the Chief of Staff left on an issue is in the thread and answering its card comments there (CH4)", async ({
  page,
}) => {
  const issue = "00000000-0000-4000-8000-000000000102";
  const chief = "00000000-0000-4000-8000-00000000000a";
  const note = [
    "```yaml",
    "fogon: note",
    "from: chief-of-staff",
    "to: [human]",
    "card:",
    "  type: question",
    "  id: ship",
    "  prompt: Ship the waitlist?",
    "  options:",
    "    - { id: go, label: Go ahead }",
    "    - { id: hold, label: Hold }",
    "  free_text: true",
    "```",
    "The waitlist is ready for you.",
  ].join("\n");
  const kitchen = new Kitchen([], {
    [issue]: [
      {
        id: "00000000-0000-4000-8000-00000000c001",
        issue_id: issue,
        author_type: "agent",
        author_id: chief,
        content: note,
        created_at: "2026-12-09T10:00:00Z",
      },
    ],
  });
  try {
    await kitchen.start();
    await kitchen.daemon.provideTo(page);
    await kitchen.waitForNote();
    await page.goto("/chat/fogon");
    await page.getByRole("button", { name: "Start the conversation" }).click();
    const thread = page.getByRole("list", { name: "Conversation" });
    await expect(thread.getByText("The waitlist is ready for you.")).toBeVisible();
    await expect(thread.getByText("FOGO-2").first()).toBeVisible();

    await thread.getByRole("button", { name: "Go ahead" }).click();
    await expect(thread.getByText("Answered: Go ahead")).toBeVisible();
    const posted = await kitchen.postedComments();
    expect(posted).toHaveLength(1);
    expect(posted[0]?.path).toBe(`/api/issues/${issue}/comments`);
    expect(posted[0]?.body.parent_id).toBe("00000000-0000-4000-8000-00000000c001");
    expect(String(posted[0]?.body.content)).toContain("reply_to: ship\nchoice: go\n");
  } finally {
    kitchen.stop();
  }
});

/** A message of the thread, as the daemon serves it. */
function message(id: string, at: string, over: Record<string, unknown>): Record<string, unknown> {
  return {
    id,
    at,
    source: "chat",
    issue: null,
    author: "chief_of_staff",
    quick_actions: [],
    failure: null,
    text: "",
    card: null,
    card_error: null,
    in_reply_to: null,
    answer: null,
    ...over,
  };
}

/** A long thread over two days: notes with cards, a long address and path, code, a failed turn and quick replies. */
function longThread(): Record<string, unknown>[] {
  const now = Date.now();
  const at = (minutesAgo: number) => new Date(now - minutesAgo * 60_000).toISOString();
  const yesterday = (minutes: number) => at(24 * 60 + minutes);
  return [
    message("chat:1", yesterday(40), {
      author: "human",
      text: "Plan the waitlist for the landing page.",
    }),
    message("chat:2", yesterday(38), {
      text: "Here is the plan. The developer takes the API first, then DevOps wires the deploy.",
      card: {
        type: "plan",
        id: "p1",
        title: "Ship the waitlist",
        steps: [
          "Write the waitlist API with double opt-in",
          "Add the form to the landing page hero",
          "Deploy behind the feature flag and watch the error rate",
        ],
        issues: ["FOGO-1", "FOGO-2"],
      },
    }),
    message("fogond:1", at(50), {
      source: "fogond",
      author: "fogond",
      card: {
        type: "approval",
        id: "11111111-1111-1111-1111-111111111111",
        station: "developer",
        role: "developer",
        issue: "FOGO-1",
        run: "r1",
        kind: "command",
        subject: "cargo-nextest",
        reason: "command_not_allowed",
        allowable: true,
        runs_code: true,
        runs_code_reason: "project_runner",
        affects_workflow: false,
        count: 2,
        refused_at: at(50),
        status: "open",
        install: null,
      },
    }),
    message("chat:3", at(20), {
      author: "human",
      text: "Why did the deploy of the devlog fail last night? I see a red run in https://github.com/fogondev/fogon/actions/runs/123456789012/job/987654321098?pr=42&check_suite_focus=true",
    }),
    message("chat:4", at(19), {
      text: [
        "The deploy failed in the migration step. The log says:",
        "",
        "```",
        "error[E0599]: no method named `with_timeout_and_retries_for_the_waitlist_store` found for struct `PgPool`",
        "  --> crates/fogon-waitlist/src/infrastructure/postgres/waitlist_store_repository.rs:118:14",
        "```",
        "",
        "The file is crates/fogon-waitlist/src/infrastructure/postgres/waitlist_store_repository.rs. DevOps is retrying it now.",
      ].join("\n"),
    }),
    message("chat:5", at(18), {
      text: "",
      failure: "the runner timed out after 600 s waiting for the database container",
    }),
    message("issue:c1", at(10), {
      source: "issue",
      issue: {
        key: "FOGO-3",
        title: "Deploy pipeline for the devlog with a much longer title than usual",
      },
      text: "The developer has one question before the fix.",
      card: {
        type: "relayed_question",
        id: "rq",
        from_role: "developer",
        issue: "FOGO-3",
        prompt: "Retry the migration with the old schema, or wait for the new one?",
        options: [
          {
            id: "retry",
            label: "Retry now",
            detail: "The devlog is back in a few minutes; the new columns stay empty.",
          },
          {
            id: "wait",
            label: "Wait for the new schema",
            detail: "One more day down, no second migration.",
          },
        ],
        free_text: true,
      },
    }),
    message("chat:6", at(2), {
      text: "Ready when you are.",
      quick_actions: [{ label: "Retry now" }, { label: "Show me the log" }],
    }),
  ];
}

test("a long thread stays in its reading column and the composer stays pinned and grows (T4)", async ({
  page,
}) => {
  test.setTimeout(120_000);
  const kitchen = new Kitchen([]);
  try {
    await kitchen.start();
    await kitchen.daemon.provideTo(page);
    // The thread and the Chief of Staff's state come from fixtures: what is drawn, not how it is fetched.
    await page.route("**/v1/chat/fogon", (route) =>
      route.fulfill({
        json: {
          project: "fogon",
          session: { id: "s1", created_at: new Date().toISOString() },
          cos_agent: "chief-of-staff",
          cos_state: "thinking",
        },
      }),
    );
    await page.route("**/v1/chat/fogon/messages?*", (route) =>
      route.fulfill({ json: { messages: longThread(), next_cursor: null } }),
    );
    await page.goto("/chat/fogon");
    const thread = page.getByRole("list", { name: "Conversation" });
    await expect(thread.getByText("Ready when you are.")).toBeVisible();
    const composer = page.locator("form").filter({ has: page.getByLabel("Message") });
    const body = page.locator("[data-page-body]");

    for (const width of [1440, 1100, 820] as const) {
      await page.setViewportSize({ width, height: 900 });
      // Nothing is wider than the pane: long addresses, paths and code wrap inside the column.
      const overflow = await body.evaluate((el) => el.scrollWidth - el.clientWidth);
      expect(overflow, `horizontal overflow at ${width}`).toBeLessThanOrEqual(0);
      // The reading column never runs past 760 px.
      const column = await thread.boundingBox();
      expect(column?.width ?? 0).toBeLessThanOrEqual(760);
      // The composer sits at the bottom edge, at the bottom and scrolled to the top of the thread.
      for (const scrollTop of [1e6, 0]) {
        await body.evaluate((el, top) => {
          el.scrollTop = top;
        }, scrollTop);
        const box = await composer.boundingBox();
        expect(box, `composer at ${width}, scrollTop ${scrollTop}`).not.toBeNull();
        expect((box?.y ?? 0) + (box?.height ?? 0)).toBeGreaterThan(900 - 40);
        expect((box?.y ?? 0) + (box?.height ?? 0)).toBeLessThanOrEqual(900);
      }
    }

    // It grows with the text, up to a cap, then scrolls inside.
    const field = page.getByLabel("Message");
    const empty = (await field.boundingBox())?.height ?? 0;
    await field.fill("one\ntwo\nthree");
    const three = (await field.boundingBox())?.height ?? 0;
    expect(three).toBeGreaterThan(empty);
    await field.fill(Array.from({ length: 40 }, (_, n) => `line ${n}`).join("\n"));
    const capped = (await field.boundingBox())?.height ?? 0;
    expect(capped).toBeLessThanOrEqual(240);
    expect(await field.evaluate((el) => el.scrollHeight > el.clientHeight)).toBe(true);
    await field.fill("");

    for (const theme of ["dark", "light"] as const) {
      await page.emulateMedia({ colorScheme: theme });
      for (const width of captureWidths([2560, 1440, 1100, 820] as const)) {
        await page.setViewportSize({ width, height: 900 });
        await page.mouse.move(width - 1, 899);
        await body.evaluate((el) => {
          el.scrollTop = el.scrollHeight;
        });
        await page.waitForTimeout(300);
        await page.screenshot({ path: `e2e/screenshots/screens/chat-long-${theme}-${width}.png` });
      }
    }
  } finally {
    kitchen.stop();
  }
});
