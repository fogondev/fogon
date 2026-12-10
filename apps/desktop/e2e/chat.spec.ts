import { expect, test } from "@playwright/test";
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
