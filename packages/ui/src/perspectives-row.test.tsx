import { render, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { PerspectivesRow } from "./index.ts";

describe("PerspectivesRow", () => {
  it("lists the six skill perspectives, all dim by default", () => {
    render(<PerspectivesRow />);
    const list = screen.getByRole("list", { name: "Perspectives" });
    const items = within(list).getAllByRole("listitem");
    expect(items.map((item) => item.getAttribute("data-perspective"))).toEqual([
      "security",
      "architecture",
      "infra",
      "frontend",
      "backend",
      "qa",
    ]);
    for (const item of items) {
      expect(item.getAttribute("data-lit")).toBe("false");
      expect(within(item).queryByText("loaded")).toBeNull();
    }
  });

  it("lights the perspectives whose skill is loaded and says so", () => {
    render(<PerspectivesRow lit={["security", "qa"]} />);
    const security = screen.getByRole("listitem", { name: /Security/ });
    expect(security.getAttribute("data-lit")).toBe("true");
    expect(within(security).getByText("loaded")).toBeDefined();
    expect(screen.getByRole("listitem", { name: /QA/ }).getAttribute("data-lit")).toBe("true");
    expect(screen.getByRole("listitem", { name: /Infra/ }).getAttribute("data-lit")).toBe("false");
  });

  it("ignores a lit skill it does not know", () => {
    render(<PerspectivesRow lit={["release-manager"]} />);
    for (const item of screen.getAllByRole("listitem")) {
      expect(item.getAttribute("data-lit")).toBe("false");
    }
  });
});
