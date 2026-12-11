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
    await expect(page.getByText("Start it in a terminal:")).toBeVisible();
    await expect(
      page.getByRole("list", { name: "Start the daemon" }).getByText("fogond", { exact: true }),
    ).toBeVisible();
    await expect(
      page.getByRole("list", { name: "Checking your stove" }).getByText("Not running"),
    ).toBeVisible();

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
      await expect(page.getByText("Start it in a terminal:")).toBeVisible();
      await page.screenshot({ path: `e2e/screenshots/welcome-${scheme}.png` });
    } finally {
      daemon.stop();
    }
  });
}

test("the window holds exactly one open /v1/events request (AC25)", async ({ page }) => {
  const daemon = new Daemon();
  try {
    await daemon.start();
    await daemon.provideTo(page);
    const open = new Set<unknown>();
    page.on("request", (request) => {
      if (new URL(request.url()).pathname === "/v1/events") {
        open.add(request);
      }
    });
    page.on("requestfinished", (request) => open.delete(request));
    page.on("requestfailed", (request) => open.delete(request));
    await page.goto("/welcome");
    await expect(page.getByText("Fogón has no kitchen set up yet")).toBeVisible();
    await expect.poll(() => open.size).toBe(1);
    await page.waitForTimeout(1500);
    expect(open.size).toBe(1);
  } finally {
    daemon.stop();
  }
});
