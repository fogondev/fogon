import { expect, test } from "@playwright/test";
import { captureWidths } from "./captures.ts";
import { Kitchen } from "./harness.ts";

// A12 against a real `fogond` on the seeded kitchen: the activity of its (still empty) history, in both themes (the
// declutter pass screenshots).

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
      for (const width of captureWidths([1440, 820])) {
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
