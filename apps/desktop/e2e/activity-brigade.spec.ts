import { expect, test } from "@playwright/test";
import { Kitchen } from "./harness.ts";

// A11 and A12 against a real `fogond` on the seeded kitchen: the brigade the daemon reads from Multica and the
// activity of its (still empty) history, in both themes (the declutter pass screenshots).

test("the brigade lists the v1 stations and opens a read-only detail (AC46)", async ({ page }) => {
  const kitchen = new Kitchen([]);
  try {
    await kitchen.start();
    await kitchen.daemon.provideTo(page);
    for (const theme of ["dark", "light"] as const) {
      await page.emulateMedia({ colorScheme: theme });
      await page.goto("/brigade");
      const list = page.getByRole("list", { name: "Stations" });
      await expect(list.getByRole("listitem")).toHaveCount(4);
      for (const name of ["chief-of-staff", "developer", "qa", "ci-gate"]) {
        await expect(list.locator(`a[href="/brigade/${name}"]`)).toBeVisible();
      }
      await page.screenshot({ path: `e2e/screenshots/brigade-${theme}.png` });
    }
    await page.goto("/brigade/developer");
    await expect(page.getByRole("region", { name: "Personality" })).toBeVisible();
    // Read-only: the one button is the Advanced disclosure, closed until it is opened.
    const advanced = page.getByRole("main").getByRole("button");
    await expect(advanced).toHaveCount(1);
    await expect(advanced).toHaveAccessibleName(/^Advanced/);
    await expect(advanced).toHaveAttribute("aria-expanded", "false");
    await advanced.click();
    await expect(page.getByRole("region", { name: "Recipe" })).toBeVisible();
    // The page scrolls inside the shell, so a tall window shows the whole open section.
    await page.setViewportSize({ width: 1100, height: 2200 });
    for (const theme of ["dark", "light"] as const) {
      await page.emulateMedia({ colorScheme: theme });
      // Let the theme's color transitions settle before the capture.
      await page.waitForTimeout(400);
      await page.screenshot({ path: `e2e/screenshots/brigade-advanced-${theme}.png` });
    }
  } finally {
    kitchen.stop();
  }
});

test("activity shows the runs and the stats of the last 7 days (AC44, AC45)", async ({ page }) => {
  const kitchen = new Kitchen([]);
  try {
    await kitchen.start();
    await kitchen.daemon.provideTo(page);
    for (const theme of ["dark", "light"] as const) {
      await page.emulateMedia({ colorScheme: theme });
      await page.goto("/activity");
      await expect(page.getByRole("heading", { name: "Activity" })).toBeVisible();
      await expect(page.getByRole("region", { name: "Stats" })).toBeVisible();
      await expect(page.getByRole("table", { name: "Runs" })).toBeVisible();
      await expect(page.getByText("The stats failed")).toBeHidden();
      await expect(page.getByText("Activity failed")).toBeHidden();
      await page.screenshot({ path: `e2e/screenshots/activity-${theme}.png` });
      // The stats sit below the runs: capture them scrolled into view, wide and at the narrowest window.
      for (const width of [1440, 820]) {
        await page.setViewportSize({ width, height: 900 });
        await page.locator("[data-page-body]").evaluate((body) => {
          body.scrollTop = body.scrollHeight;
        });
        await page.waitForTimeout(300);
        await page.screenshot({ path: `e2e/screenshots/activity-stats-${theme}-${width}.png` });
      }
      // The date filter is the app's own picker, not the browser's date input.
      await page.getByRole("button", { name: /^Dates:/ }).click();
      await expect(page.getByRole("grid")).toBeVisible();
      await expect(page.locator('input[type="date"]')).toHaveCount(0);
      await page.waitForTimeout(300);
      await page.screenshot({ path: `e2e/screenshots/activity-dates-${theme}-820.png` });
      await page.keyboard.press("Escape");
      await page.setViewportSize({ width: 1440, height: 900 });
    }
  } finally {
    kitchen.stop();
  }
});
