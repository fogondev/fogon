import { expect, test } from "@playwright/test";
import { Daemon } from "./harness.ts";

test.beforeEach(({ page }) => {
  // AC7: no request leaves for any host but the dev server and the local daemon.
  page.on("request", (request) => {
    const url = new URL(request.url());
    if (url.protocol === "http:" || url.protocol === "https:") {
      expect(
        url.host === "localhost:1420" || url.hostname === "127.0.0.1",
        `request to ${url.host}`,
      ).toBe(true);
    }
  });
});

test("with no daemon the welcome screen says so with the command, and connects when it starts (AC19)", async ({
  page,
}) => {
  const daemon = new Daemon();
  try {
    await daemon.provideTo(page);
    await page.goto("/welcome");
    await expect(page.getByText("Fogón's daemon is not running.")).toBeVisible();
    await expect(page.getByText("fogond", { exact: true })).toBeVisible();

    await daemon.start();
    // Within 3 seconds, with no reload (the screen asks again every 2 seconds).
    await expect(page.getByText("Fogón has no kitchen set up yet")).toBeVisible({ timeout: 3000 });

    // AC17: nothing the page stored holds the token.
    const token = daemon.token();
    const stored = await page.evaluate(async () => ({
      local: JSON.stringify({ ...window.localStorage }),
      session: JSON.stringify({ ...window.sessionStorage }),
      cookie: document.cookie,
      databases: JSON.stringify(await indexedDB.databases()),
    }));
    expect(Object.values(stored).join(" ")).not.toContain(token);
    expect(JSON.stringify(await page.context().cookies())).not.toContain(token);
  } finally {
    daemon.stop();
  }
});

for (const scheme of ["dark", "light"] as const) {
  test(`the welcome screen in the ${scheme} theme (declutter pass screenshots)`, async ({
    page,
  }) => {
    const daemon = new Daemon();
    try {
      await daemon.provideTo(page);
      await page.emulateMedia({ colorScheme: scheme });
      await page.goto("/welcome");
      await expect(page.getByText("Fogón's daemon is not running.")).toBeVisible();
      await page.screenshot({ path: `e2e/screenshots/welcome-${scheme}.png` });
    } finally {
      daemon.stop();
    }
  });
}
