import { expect, test } from "@playwright/test";
import { Kitchen } from "./harness.ts";

test("opening a folder without .fogon/ creates the project on the orchestrator and opens its own chat (S1, S2, S7)", async ({
  page,
}) => {
  const kitchen = new Kitchen([]);
  try {
    await kitchen.start();
    await kitchen.daemon.provideTo(page);
    const folder = kitchen.daemon.makeClone("alpha");
    // The system's folder picker does not exist in a browser: the page answers with the clone.
    await page.exposeFunction("__FOGON_E2E_PICK_FOLDER__", () => folder);

    await page.goto("/chat/fogon");
    const projects = page.locator(`nav[aria-label="Projects"]`);
    await expect(projects.getByRole("link", { name: /fogon/ })).toBeVisible();
    await expect(projects.getByRole("link", { name: /alpha/ })).toBeHidden();

    await projects.getByRole("button", { name: "Open folder…" }).click();
    const dialog = page.getByRole("dialog");
    await expect(dialog.getByText(/There is no .fogon\/ here/)).toBeVisible();
    await expect(dialog.getByRole("textbox", { name: "Project name" })).toHaveValue("alpha");
    await dialog.getByRole("button", { name: "Open project" }).click();

    // No terminal step and no daemon restart: the project is in the sidebar (behind the modal dialog) as soon as
    // the daemon registered it.
    await expect(projects.getByRole("link", { name: /alpha/, includeHidden: true })).toBeAttached();
    // The project is on the orchestrator already: there is nothing to sync before its chat opens.
    await dialog.getByRole("button", { name: "Open chat" }).click();
    await expect(page).toHaveURL(/\/chat\/alpha(\/|$)/);
    await expect(projects.getByRole("link", { name: /alpha/ })).toHaveAttribute(
      "aria-current",
      "page",
    );
    await expect(page.getByRole("heading", { name: "Agent" })).toBeVisible();
    // Its chat starts with no conversation: one click opens one with the project's agent.
    await page.getByRole("button", { name: "New conversation" }).first().click();
    await expect(page.getByLabel("Message")).toBeVisible({ timeout: 20_000 });

    // The declutter pass screenshots: two projects, the open one lit, the pointer on it (its remove action shows).
    for (const theme of ["dark", "light"] as const) {
      await page.emulateMedia({ colorScheme: theme });
      await projects.getByRole("link", { name: /alpha/ }).hover();
      await expect(projects.getByRole("button", { name: "Remove project alpha" })).toBeVisible();
      // Let the 150 ms color transitions of the theme switch and the hover settle before the capture.
      await page.waitForTimeout(400);
      await page.screenshot({ path: `e2e/screenshots/chat-${theme}.png` });
    }
  } finally {
    kitchen.stop();
  }
});

test("a folder that already has .fogon/ is loaded from it", async ({ page }) => {
  const kitchen = new Kitchen([]);
  try {
    await kitchen.start();
    await kitchen.daemon.provideTo(page);
    const folder = kitchen.daemon.makeClone("bravo", { withFogon: true });
    await page.exposeFunction("__FOGON_E2E_PICK_FOLDER__", () => folder);

    await page.goto("/chat/fogon");
    const projects = page.locator(`nav[aria-label="Projects"]`);
    await projects.getByRole("button", { name: "Open folder…" }).click();
    const dialog = page.getByRole("dialog");
    await expect(dialog.getByText(/Found .fogon\/ here/)).toBeVisible();
    await expect(dialog.getByRole("textbox", { name: "Project name" })).toHaveCount(0);
    await dialog.getByRole("button", { name: "Open project" }).click();
    await expect(projects.getByRole("link", { name: /bravo/, includeHidden: true })).toBeAttached();
  } finally {
    kitchen.stop();
  }
});
