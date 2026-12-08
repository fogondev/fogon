import { expect, test } from "@playwright/test";

// AC9c: every fixture of packages/ui opens in both themes and is screenshot under e2e/screenshots/gallery/.
// The fixture names come from the page itself, so a new fixture is covered without touching this file.
test("every base-component fixture renders in both themes", async ({ page }) => {
  await page.goto("/dev/gallery/components?theme=dark");
  // `goto` returns at `load`, before React renders the page, and `evaluateAll` does not wait: wait first.
  const sections = page.locator("[data-fixture-name]");
  await expect(sections.first()).toBeVisible();
  const names = await sections.evaluateAll((nodes) =>
    nodes.map((node) => node.getAttribute("data-fixture-name") ?? ""),
  );
  expect(names.length).toBeGreaterThanOrEqual(15);

  for (const theme of ["dark", "light"] as const) {
    await page.goto(`/dev/gallery/components?theme=${theme}`);
    await expect(page.locator("html")).toHaveAttribute("data-theme", theme);
    await expect(sections).toHaveCount(names.length);
    await page.screenshot({
      path: `e2e/screenshots/gallery/components-${theme}.png`,
      fullPage: true,
    });

    for (const name of names) {
      await page.goto(`/dev/gallery/components?theme=${theme}&fixture=${name}`);
      await expect(page.locator(`[data-fixture-name="${name}"]`)).toBeVisible();
      if (name === "toast") {
        await expect(page.getByText("Order up!", { exact: true })).toBeVisible();
      }
      if (name.endsWith("dialog")) {
        await expect(page.getByRole("dialog")).toBeVisible();
      }
      await page.screenshot({ path: `e2e/screenshots/gallery/${name}-${theme}.png` });
    }
  }
});

test("the destructive button is neutral on the page and destructive in the confirm dialog", async ({
  page,
}) => {
  // `?theme=` is applied after the first render and buttons fade their colors: wait for the theme, and
  // turn transitions off, so the colors read are the final ones and not a moment of the fade.
  const open = async (fixture: string) => {
    await page.goto(`/dev/gallery/components?theme=dark&fixture=${fixture}`);
    await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
    await page.addStyleTag({
      content: "*,*::before,*::after{transition:none!important;animation:none!important}",
    });
  };

  await open("buttons");
  const secondary = await page
    .getByRole("button", { name: "secondary · default" })
    .evaluate((node) => getComputedStyle(node).backgroundColor);
  await expect(page.getByRole("button", { name: "destructive · default" })).toHaveCSS(
    "background-color",
    secondary,
  );

  await open("confirm-dialog");
  const remove = page.getByRole("dialog").getByRole("button", { name: "Remove", exact: true });
  await expect(remove).toHaveCSS("background-color", "rgb(255, 107, 107)");
});
