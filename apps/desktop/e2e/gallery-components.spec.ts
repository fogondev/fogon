import { expect, test } from "@playwright/test";

// AC9c: every fixture of packages/ui opens in both themes and is screenshot under e2e/screenshots/gallery/.
// The fixture names come from the page itself, so a new fixture is covered without touching this file.
// One test per theme: each captures every fixture (about 40), which outgrows the default 30 s on CI.
for (const theme of ["dark", "light"] as const) {
  test(`every base-component fixture renders in the ${theme} theme`, async ({ page }) => {
    test.setTimeout(120_000);
    await page.goto(`/dev/gallery/components?theme=${theme}`);
    // `goto` returns at `load`, before React renders the page, and `evaluateAll` does not wait: wait first.
    const sections = page.locator("[data-fixture-name]");
    await expect(sections.first()).toBeVisible();
    const names = await sections.evaluateAll((nodes) =>
      nodes.map((node) => node.getAttribute("data-fixture-name") ?? ""),
    );
    expect(names.length).toBeGreaterThanOrEqual(15);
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
      if (name.endsWith("dialog") || name === "sheet") {
        await expect(page.getByRole("dialog")).toBeVisible();
      }
      if (name === "menu") {
        await expect(page.getByRole("menu")).toBeVisible();
      }
      // Popovers fade in: capture them settled, not halfway.
      await page.screenshot({
        path: `e2e/screenshots/gallery/${name}-${theme}.png`,
        animations: "disabled",
      });
      // Row hover shows the actions over the trailing content: capture it, the parked pointer never does.
      if (name === "list") {
        await page.getByRole("link", { name: /FOGO-4/ }).hover();
        await page.screenshot({
          path: `e2e/screenshots/gallery/list-hover-${theme}.png`,
          animations: "disabled",
        });
      }
    }
  });
}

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

test("a disabled primary button stays readable in both themes (at least 4.5:1)", async ({
  page,
}) => {
  for (const theme of ["dark", "light"] as const) {
    await page.goto(`/dev/gallery/components?theme=${theme}&fixture=buttons`);
    await expect(page.locator("html")).toHaveAttribute("data-theme", theme);
    await page.addStyleTag({
      content: "*,*::before,*::after{transition:none!important;animation:none!important}",
    });
    const disabled = page.getByRole("button", { name: "disabled" }).first();
    await expect(disabled).toBeDisabled();
    // Fading the whole control was the bug: the fill and the ink must carry the contrast on their own.
    await expect(disabled).toHaveCSS("opacity", "1");
    const ratio = await disabled.evaluate((node) => {
      const style = getComputedStyle(node);
      const channels = (color: string) => (color.match(/[\d.]+/g) ?? []).slice(0, 3).map(Number);
      const luminance = (color: string) => {
        const [r = 0, g = 0, b = 0] = channels(color).map((value) => {
          const c = value / 255;
          return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
        });
        return 0.2126 * r + 0.7152 * g + 0.0722 * b;
      };
      const [high, low] = [luminance(style.color), luminance(style.backgroundColor)].sort(
        (a, b) => b - a,
      );
      return ((high ?? 0) + 0.05) / ((low ?? 0) + 0.05);
    });
    expect(ratio, theme).toBeGreaterThanOrEqual(4.5);
  }
});

// A ticket's journey (T6 round 2): rail → burner → pass with the screens' `useArrivals`, each step moving one ticket
// and only that one animating. Frames under e2e/screenshots/frames/ (gitignored; looked at, not compared): each step
// at 0, 120, 300, 700 and 1500 ms after the click, both themes, and the landing again with reduced motion.
test("records a ticket's journey from the rail onto a burner and up to the pass", async ({
  page,
}) => {
  test.setTimeout(90_000);
  await page.setViewportSize({ width: 1240, height: 760 });
  const open = async (theme: "dark" | "light") => {
    await page.goto(`/dev/gallery/components?theme=${theme}&fixture=ticket-journey`);
    await expect(page.locator("html")).toHaveAttribute("data-theme", theme);
    const fixture = page.locator('[data-fixture-name="ticket-journey"]');
    await expect(fixture.locator("[data-journey-step]")).toBeVisible();
    await page.mouse.move(1239, 759);
    return fixture;
  };
  const steps = ["fired", "landed", "up"] as const;
  for (const theme of ["dark", "light"] as const) {
    const fixture = await open(theme);
    // The first render is still: nothing drops, lands or rises.
    await expect(fixture.locator(".fogon-hang, .fogon-land, .fogon-rise-up")).toHaveCount(0);
    await page.waitForTimeout(300);
    await fixture.screenshot({ path: `e2e/screenshots/frames/journey-${theme}-0-start.png` });
    for (const [index, name] of steps.entries()) {
      await fixture.getByRole("button", { name: /onto the rail|takes|up to the pass/ }).click();
      let elapsed = 0;
      for (const at of [0, 120, 300, 700, 1500]) {
        await page.waitForTimeout(at - elapsed);
        elapsed = at;
        await fixture.screenshot({
          path: `e2e/screenshots/frames/journey-${theme}-${index + 1}-${name}-${at}ms.png`,
        });
      }
      // Only what moved animates.
      if (name === "fired") {
        await expect(fixture.locator(".fogon-hang")).toHaveCount(1);
      } else if (name === "landed") {
        await expect(fixture.locator("[data-landing]")).toHaveAttribute("data-landing", "FOGO-4");
      } else {
        await expect(fixture.locator(".fogon-rise-up")).toHaveCount(1);
        await expect(fixture.locator("[data-order-up]")).toHaveAttribute("data-lit", "true");
      }
    }
  }
  // Reduced motion: the landing fades in place, the scrap of paper never shows, the petals do not catch.
  await page.emulateMedia({ reducedMotion: "reduce" });
  const fixture = await open("dark");
  await fixture.getByRole("button", { name: /onto the rail/ }).click();
  await fixture.getByRole("button", { name: /takes/ }).click();
  await expect(fixture.locator("[data-landing]")).toHaveCount(1);
  await expect(fixture.locator(".fogon-land")).toBeHidden();
  await page.waitForTimeout(120);
  await fixture.screenshot({ path: "e2e/screenshots/frames/journey-dark-reduced-landed.png" });
});
