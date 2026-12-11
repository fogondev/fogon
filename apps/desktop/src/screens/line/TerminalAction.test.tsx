import { render } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { TerminalAction } from "./actions.tsx";

// A long path in a narrow well wraps at its folders, never inside a name (T6 round 1, LN-4).
describe("TerminalAction", () => {
  it("offers a line break after every folder of a path, and keeps the text whole", () => {
    const { container } = render(
      <TerminalAction text="Edited site/src/components/Pricing.astro" />,
    );
    const code = container.querySelector("code");
    expect(code?.textContent).toBe("site/src/components/Pricing.astro");
    expect(code?.querySelectorAll("wbr")).toHaveLength(3);
    expect(code?.lastChild?.textContent).toBe("Pricing.astro");
  });

  it("offers no break in an object without a folder", () => {
    const { container } = render(<TerminalAction text="Ran pnpm" />);
    expect(container.querySelectorAll("wbr")).toHaveLength(0);
  });
});
