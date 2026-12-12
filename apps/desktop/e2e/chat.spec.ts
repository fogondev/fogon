import { expect, test } from "@playwright/test";
import { captureWidths } from "./captures.ts";
import { message, mockConversation, proposal } from "./conversations.ts";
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
      if (new URL(request.url()).pathname.startsWith("/v1/conversations")) {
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

/** A long thread over two days: a long address and path, code, a failed turn and a proposal waiting for the person. */
function longThread(): Record<string, unknown>[] {
  const now = Date.now();
  const at = (minutesAgo: number) => new Date(now - minutesAgo * 60_000);
  const yesterday = (minutes: number) => at(24 * 60 + minutes);
  return [
    message(1, "human", "Plan the waitlist for the landing page.", yesterday(40)),
    message(2, "agent", "Here is the plan. The API comes first, then the deploy.", yesterday(38)),
    message(
      3,
      "human",
      "Why did the deploy of the devlog fail last night? I see a red run in https://github.com/fogondev/fogon/actions/runs/123456789012/job/987654321098?pr=42&check_suite_focus=true",
      at(20),
    ),
    message(
      4,
      "agent",
      [
        "The deploy failed in the migration step. The log says:",
        "",
        "```",
        "error[E0599]: no method named `with_timeout_and_retries_for_the_waitlist_store` found for struct `PgPool`",
        "  --> crates/fogon-waitlist/src/infrastructure/postgres/waitlist_store_repository.rs:118:14",
        "```",
        "",
        "The file is crates/fogon-waitlist/src/infrastructure/postgres/waitlist_store_repository.rs.",
      ].join("\n"),
      at(19),
    ),
    message(5, "human", "Fix it.", at(18)),
    message(
      6,
      "agent",
      "This turn did not finish (failed): the runner timed out after 600 s waiting for the database container. Write again to retry.",
      at(17),
    ),
    message(7, "human", "Try again, and propose it as a ticket.", at(3)),
    message(8, "agent", "I wrote it up as a ticket. Confirm it and I will start.", at(2)),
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
    // The thread comes from a fixture: what is drawn, not how it is fetched.
    await mockConversation(page, {
      messages: longThread(),
      proposals: [proposal()],
      spent: 96_000,
      budget: 200_000,
    });
    await page.goto("/chat/fogon");
    const thread = page.getByRole("list", { name: "Conversation" });
    await expect(thread.getByText("I wrote it up as a ticket.")).toBeVisible();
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
