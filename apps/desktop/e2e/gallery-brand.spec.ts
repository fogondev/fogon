import { expect, test } from "@playwright/test";

// AC14b: every brand fixture (the marks, faces x perspectives, the six states) opens in both themes and is screenshot
// under e2e/screenshots/gallery/brand/. The fixture names come from the page itself.
test("every brand fixture renders in both themes", async ({ page }) => {
  await page.goto("/dev/gallery/brand?theme=dark");
  const sections = page.locator("[data-fixture-name]");
  await expect(sections.first()).toBeVisible();
  const names = await sections.evaluateAll((nodes) =>
    nodes.map((node) => node.getAttribute("data-fixture-name") ?? ""),
  );
  // marks + 6 perspectives with gear and one without + the characters (32, 104, reduced, sizes, celebrate) + 6 states.
  expect(names).toHaveLength(1 + 7 + 5 + 6);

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
  // The gallery's own wordmark, not the sidebar's brand row.
  const wordmark = page.getByTestId("gallery").locator("svg[data-wordmark]");
  await expect(wordmark).toBeVisible();
  await expect(wordmark.locator("text")).toHaveCount(0);
});

test("a perspective's character moves by its state: cooking flickers, waiting bobs, a list stays calm", async ({
  page,
}) => {
  await page.goto("/dev/gallery/brand?theme=dark&fixture=characters-104");
  const cooking = page.locator(
    'svg[data-character][data-perspective="frontend"][data-state="cooking"]',
  );
  await expect(cooking).toHaveAttribute("data-motion", "lively");
  await expect(cooking.locator(".rc-fig")).toHaveCSS("animation-name", "rc-flick");
  await expect(cooking.locator(".rc-t:not(.rc-t2):not(.rc-t3)").first()).toHaveCSS(
    "animation-name",
    "fe-tA",
  );
  await expect(cooking.locator(".rc-sp").first()).toHaveCSS("animation-name", "rc-spark");
  const waiting = page.locator('svg[data-character][data-perspective="qa"][data-state="waiting"]');
  await expect(waiting.locator(".rc-fig")).toHaveCSS("animation-name", "rc-bob");
  const failed = page.locator(
    'svg[data-character][data-perspective="frontend"][data-state="failed"]',
  );
  await expect(failed.locator(".rc-smoke").first()).toHaveCSS("animation-name", "rc-smoke");

  // At 32 px the list budget: cooking and waiting loop, blocked and failed hold still.
  await page.goto("/dev/gallery/brand?theme=dark&fixture=characters-32");
  const row = (role: string, state: string) =>
    page.locator(`svg[data-character][data-perspective="${role}"][data-state="${state}"]`);
  await expect(row("frontend", "cooking")).toHaveAttribute("data-motion", "calm");
  await expect(
    row("frontend", "cooking").locator(".rc-t:not(.rc-t2):not(.rc-t3)").first(),
  ).toHaveCSS("animation-name", "fe-tA");
  await expect(row("qa", "waiting").locator(".rc-fig")).toHaveCSS("animation-name", "rc-bob-soft");
  await expect(row("frontend", "blocked").locator(".rc-fig")).toHaveCSS("animation-name", "none");
  await expect(row("frontend", "failed").locator(".rc-fig")).toHaveCSS("animation-name", "none");
});

test("done hops for about three seconds and settles", async ({ page }) => {
  await page.goto("/dev/gallery/brand?theme=dark&fixture=character-celebrate");
  const done = page.locator('svg[data-character][data-perspective="frontend"]');
  await expect(done).toHaveAttribute("data-celebrate", "true");
  await expect(done.locator(".rc-fig")).toHaveCSS("animation-name", "rc-hop");
  await expect(done).not.toHaveAttribute("data-celebrate", "true", { timeout: 5_000 });
  await expect(done.locator(".rc-fig")).toHaveCSS("animation-name", "none");
});

test("with prefers-reduced-motion no character loops, and the state still shows", async ({
  page,
}) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/dev/gallery/brand?theme=dark&fixture=characters-104");
  const characters = page.locator("svg[data-character]");
  await expect(characters.first()).toBeVisible();
  const count = await characters.count();
  for (let index = 0; index < count; index += 1) {
    await expect(characters.nth(index)).toHaveAttribute("data-motion", "still");
  }
  const animated = page.locator("svg[data-character] :is(.rc-fig, .rc-t, .rc-h, .rc-sp, .rc-eye)");
  const total = await animated.count();
  for (let index = 0; index < total; index += 25) {
    await expect(animated.nth(index)).toHaveCSS("animation-name", "none");
  }
  await expect(
    page.locator('svg[data-character][data-perspective="frontend"][data-state="failed"]'),
  ).toHaveAttribute("data-face", "dazed");
});

// A few stills over about a second of a cooking and a celebrating character, to see that the loops really run
// (e2e/screenshots/frames/, gitignored; not compared, only looked at).
test("records a short frame sequence of cooking and done", async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 700 });
  for (const [fixture, role] of [
    ["character-sizes", "frontend"],
    ["character-celebrate", "frontend"],
  ] as const) {
    await page.goto(`/dev/gallery/brand?theme=dark&fixture=${fixture}`);
    const target = page.locator(
      `[data-testid="ember-${role}-${fixture === "character-sizes" ? "128" : "done"}"]`,
    );
    await expect(target).toBeVisible();
    for (let frame = 0; frame < 4; frame += 1) {
      await target.screenshot({ path: `e2e/screenshots/frames/${fixture}-${frame}.png` });
      await page.waitForTimeout(260);
    }
  }
});
