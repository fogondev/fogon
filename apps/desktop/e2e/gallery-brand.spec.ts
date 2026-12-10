import { expect, test } from "@playwright/test";

// AC14b: every brand fixture (the marks, faces x stations, the six states) opens in both themes and is screenshot
// under e2e/screenshots/gallery/brand/. The fixture names come from the page itself.
test("every brand fixture renders in both themes", async ({ page }) => {
  await page.goto("/dev/gallery/brand?theme=dark");
  const sections = page.locator("[data-fixture-name]");
  await expect(sections.first()).toBeVisible();
  const names = await sections.evaluateAll((nodes) =>
    nodes.map((node) => node.getAttribute("data-fixture-name") ?? ""),
  );
  // marks + 5 stations and the custom one + 6 states.
  expect(names).toHaveLength(1 + 6 + 6);

  for (const theme of ["dark", "light"] as const) {
    await page.goto(`/dev/gallery/brand?theme=${theme}`);
    await expect(page.locator("html")).toHaveAttribute("data-theme", theme);
    await expect(sections).toHaveCount(names.length);
    // The contact sheet: the whole brand page in one image.
    await page.screenshot({
      path: `e2e/screenshots/gallery/brand/contact-sheet-${theme}.png`,
      fullPage: true,
    });

    for (const name of names) {
      await page.goto(`/dev/gallery/brand?theme=${theme}&fixture=${name}`);
      await expect(page.locator("html")).toHaveAttribute("data-theme", theme);
      const section = page.locator(`[data-fixture-name="${name}"]`);
      await expect(section).toBeVisible();
      const marks = section.locator("svg[role=img]");
      const count = await marks.count();
      expect(count).toBeGreaterThan(0);
      for (let index = 0; index < count; index += 1) {
        await expect(marks.nth(index)).toBeVisible();
      }
      await page.screenshot({ path: `e2e/screenshots/gallery/brand/${name}-${theme}.png` });
    }
  }
});

test("the working state flickers and the idle state breathes, with the kit's keyframes", async ({
  page,
}) => {
  await page.goto("/dev/gallery/brand?theme=dark&fixture=state-working");
  const working = page.locator('svg[data-state="working"]');
  await expect(working).toBeVisible();
  // Each tongue keeps the kit's own loop: the plain one fe-tA, the second fe-tB.
  await expect(working.locator(".fe-t:not(.fe-t2):not(.fe-t3)").first()).toHaveCSS(
    "animation-name",
    "fe-tA",
  );
  await expect(working.locator(".fe-t2").first()).toHaveCSS("animation-name", "fe-tB");
  await expect(working.locator(".fe-h").first()).toHaveCSS("animation-name", "fe-hv");

  await page.goto("/dev/gallery/brand?theme=dark&fixture=state-idle");
  const idle = page.locator('main svg[data-state="idle"]');
  await expect(idle).toBeVisible();
  await expect(idle.locator(".fe-bd")).toHaveCSS("animation-name", "fe-bd");
  await expect(idle.locator(".fe-t").first()).toHaveCSS("animation-name", "none");
});

test("with prefers-reduced-motion every mascot loop stops", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  for (const name of ["state-working", "state-shipped", "state-listening", "marks"]) {
    await page.goto(`/dev/gallery/brand?theme=dark&fixture=${name}`);
    const section = page.locator(`[data-fixture-name="${name}"]`);
    await expect(section).toBeVisible();
    const animated = section.locator(".fe-t, .fe-bd, .fe-h, .fe-sp, .fe-eye");
    const count = await animated.count();
    expect(count).toBeGreaterThan(0);
    for (let index = 0; index < count; index += 1) {
      await expect(animated.nth(index)).toHaveCSS("animation-name", "none");
    }
  }
});

test("the wordmark has no text element and uses no font", async ({ page }) => {
  await page.goto("/dev/gallery/brand?theme=dark&fixture=marks");
  const wordmark = page.locator("svg[data-wordmark]");
  await expect(wordmark).toBeVisible();
  await expect(wordmark.locator("text")).toHaveCount(0);
});
