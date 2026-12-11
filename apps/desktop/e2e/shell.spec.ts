import { expect, type Page, test } from "@playwright/test";
import { captureWidths } from "./captures.ts";
import { Kitchen } from "./harness.ts";

// The adaptive shell (odd/tasks/desktop-design-system.md, T3): the sidebar expanded, as an icon rail and as the rail
// opened over the content, in both themes at the three window widths of the design loop, captured into
// `e2e/screenshots/shell/` (gitignored), plus the behavior a real browser decides: the rail below 1100 px, the
// toggle, the resize and the scroll fades.

const THEMES = ["dark", "light"] as const;
const HEIGHT = 900;

/** A kitchen with more projects than the brand's one, one of them not synced yet, so the rail has real rows. */
const PROJECTS = [
  "fogon",
  "landing",
  "waitlist-api",
  "devlog",
  "infra",
  "design-system",
  "mobile",
  "billing",
  "analytics",
  "docs",
  "support-bot",
  "status-page",
  "growth",
  "search",
].map((name, at) => ({
  name,
  path: `/Users/me/${name}`,
  source: at === 0 ? "config" : "folder",
  repos: [{ url: `https://github.com/acme/${name}`, home: true }],
  base_branch: "develop",
  synced: at !== 3,
  chat: at !== 3,
}));

const sidebar = (page: Page) => page.getByRole("complementary", { name: "Sidebar" });

async function settle(page: Page, width: number, height = HEIGHT): Promise<void> {
  await expect(page.locator('[aria-busy="true"]')).toHaveCount(0, { timeout: 30_000 });
  // Keep the pointer off the content so no hover state is captured; let the 200 ms width move end.
  await page.mouse.move(width - 1, height - 1);
  await page.waitForTimeout(400);
}

let kitchen: Kitchen;

test.beforeEach(async ({ page }) => {
  kitchen = new Kitchen([]);
  await kitchen.start();
  await kitchen.daemon.provideTo(page);
  await page.route("**/v1/projects", (route) =>
    route.fulfill({ json: { projects: PROJECTS, warnings: [] } }),
  );
});

test.afterEach(() => kitchen.stop());

test("captures the shell expanded, as a rail and with the rail opened, in both themes", async ({
  page,
}) => {
  test.setTimeout(180_000);
  await page.setViewportSize({ width: 1440, height: HEIGHT });
  await page.goto("/service");
  await expect(sidebar(page).getByRole("link", { name: "waitlist-api" })).toBeVisible();
  for (const theme of THEMES) {
    await page.emulateMedia({ colorScheme: theme });
    for (const width of captureWidths([2560, 1440, 1100] as const)) {
      await page.setViewportSize({ width, height: HEIGHT });
      await expect(sidebar(page)).toHaveAttribute("data-sidebar", "expanded");
      await settle(page, width);
      await page.screenshot({ path: `e2e/screenshots/shell/expanded-${theme}-${width}.png` });
    }
    for (const width of [1440, 1100, 820] as const) {
      await page.setViewportSize({ width, height: HEIGHT });
      if (width !== 820) {
        await page.getByRole("button", { name: "Collapse sidebar" }).click();
      }
      await expect(sidebar(page)).toHaveAttribute("data-sidebar", "rail");
      await settle(page, width);
      await page.screenshot({ path: `e2e/screenshots/shell/rail-${theme}-${width}.png` });
      if (width !== 820) {
        await page.getByRole("button", { name: "Expand sidebar" }).click();
        await expect(sidebar(page)).toHaveAttribute("data-sidebar", "expanded");
      }
    }
    // The rail with a tooltip, and opened over the content.
    await page
      .getByRole("navigation", { name: "Kitchen" })
      .getByRole("link", { name: "Activity" })
      .focus();
    await expect(page.getByRole("tooltip", { name: "Activity" })).toBeVisible();
    await page.waitForTimeout(300);
    await page.screenshot({ path: `e2e/screenshots/shell/rail-tooltip-${theme}-820.png` });
    await page.getByRole("button", { name: "Expand sidebar" }).click();
    await expect(sidebar(page)).toHaveAttribute("data-sidebar", "overlay");
    await settle(page, 820);
    await page.screenshot({ path: `e2e/screenshots/shell/overlay-${theme}-820.png` });
    await page.keyboard.press("Escape");
    await expect(sidebar(page)).toHaveAttribute("data-sidebar", "rail");
    // Esc put the keyboard focus on the toggle: drop it so the next theme starts unfocused.
    await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
    await page.setViewportSize({ width: 1440, height: HEIGHT });
  }
});

test("the overlay floats over the content: the page keeps its place", async ({ page }) => {
  await page.setViewportSize({ width: 820, height: HEIGHT });
  await page.goto("/service");
  const heading = page.getByRole("heading", { level: 1 });
  const before = await heading.boundingBox();
  await page.getByRole("button", { name: "Expand sidebar" }).click();
  await expect(sidebar(page)).toHaveAttribute("data-sidebar", "overlay");
  await page.waitForTimeout(300);
  expect(await heading.boundingBox()).toEqual(before);
  // The rail is 56 px; the overlay is the expanded width over the content.
  const panel = sidebar(page).locator("[data-sidebar-panel]");
  expect((await sidebar(page).boundingBox())?.width).toBe(56);
  expect((await panel.boundingBox())?.width).toBe(240);
  await page.mouse.click(700, 450);
  await expect(sidebar(page)).toHaveAttribute("data-sidebar", "rail");
});

test("the edge drags the width, and it is kept after a reload", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: HEIGHT });
  await page.goto("/service");
  const handle = page.getByRole("separator", { name: "Resize sidebar" });
  const box = await handle.boundingBox();
  if (box === null) {
    throw new Error("the resize handle is not on screen");
  }
  await page.mouse.move(box.x + box.width / 2, box.y + 200);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width / 2 + 50, box.y + 200, { steps: 5 });
  await page.mouse.up();
  await expect(handle).toHaveAttribute("aria-valuenow", "290");
  await page.reload();
  await expect(page.getByRole("separator", { name: "Resize sidebar" })).toHaveAttribute(
    "aria-valuenow",
    "290",
  );
  await page.waitForTimeout(300);
  expect((await sidebar(page).boundingBox())?.width).toBe(290);
});

test("the scroll fades show at the edge that has more, on a short window", async ({ page }) => {
  await page.setViewportSize({ width: 1100, height: 560 });
  await page.goto("/service");
  const middle = sidebar(page).locator(".fogon-scroll-fade");
  await expect(middle).toHaveAttribute("data-fade-bottom", "true");
  await expect(middle).toHaveAttribute("data-fade-top", "false");
  for (const theme of THEMES) {
    await page.emulateMedia({ colorScheme: theme });
    await settle(page, 1100, 560);
    await page.screenshot({ path: `e2e/screenshots/shell/fade-${theme}-1100x560.png` });
  }
  await middle.evaluate((element) => {
    element.scrollTop = element.scrollHeight;
  });
  await expect(middle).toHaveAttribute("data-fade-top", "true");
  await expect(middle).toHaveAttribute("data-fade-bottom", "false");
});
