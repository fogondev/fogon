import { expect, test } from "@playwright/test";

const ALLOWED_HOSTS = new Set(["localhost:1420"]);

test.beforeEach(({ page }) => {
  // AC7: no request to any host but the dev server (fonts and everything else come from the bundle).
  page.on("request", (request) => {
    const url = new URL(request.url());
    if (url.protocol === "http:" || url.protocol === "https:") {
      expect(ALLOWED_HOSTS.has(url.host), `request to ${url.host}`).toBe(true);
    }
  });
});

for (const theme of ["dark", "light"] as const) {
  test(`the tokens page renders in the ${theme} theme`, async ({ page }) => {
    await page.goto(`/dev/gallery/tokens?theme=${theme}`);
    await expect(page.getByTestId("gallery")).toBeVisible();
    await expect(page.getByText("surface-background")).toBeVisible();
    await expect(page.locator("html")).toHaveAttribute("data-theme", theme);
    await page.screenshot({ path: `e2e/screenshots/tokens-${theme}.png`, fullPage: true });
  });
}

test("with no pick the app follows the system, and a pick survives a reload", async ({ page }) => {
  await page.emulateMedia({ colorScheme: "light" });
  await page.goto("/service");
  await expect(page.locator("html")).not.toHaveAttribute("data-theme", /.*/);
  const background = () => page.evaluate(() => getComputedStyle(document.body).backgroundColor);
  expect(await background()).toBe("rgb(250, 247, 244)");

  await page.evaluate(() => window.localStorage.setItem("fogon.ui.theme", "dark"));
  await page.reload();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
  expect(await background()).toBe("rgb(14, 11, 9)");
});

test("an unknown route shows not-found", async ({ page }) => {
  await page.goto("/nope");
  await expect(page.getByTestId("not-found")).toBeVisible();
});

test("the bundled brand fonts load and are the ones the page uses", async ({ page }) => {
  await page.goto("/dev/gallery/tokens?theme=dark");
  await expect(page.getByText("surface-background")).toBeVisible();
  // The tokens page sets both sans text and mono values; the faces load when text first uses them.
  const loaded = await page.evaluate(async () => {
    await document.fonts.ready;
    return [...document.fonts]
      .filter((face) => face.status === "loaded")
      .map((face) => face.family.replaceAll('"', ""));
  });
  expect(loaded).toContain("Inter Variable");
  expect(loaded).toContain("JetBrains Mono Variable");
  const families = await page.evaluate(() => ({
    sans: getComputedStyle(document.body).fontFamily,
    mono: getComputedStyle(document.querySelector(".font-mono") as Element).fontFamily,
  }));
  expect(families.sans.startsWith('"Inter Variable"')).toBe(true);
  expect(families.mono.startsWith('"JetBrains Mono Variable"')).toBe(true);
});
