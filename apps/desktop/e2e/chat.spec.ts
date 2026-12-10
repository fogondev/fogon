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
