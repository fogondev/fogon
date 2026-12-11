import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { Button, CodeBlock, IssueLink, SidePanel } from "./index.ts";

describe("CodeBlock as a well", () => {
  it("sits on the well surface and numbers its lines when asked, the numbers out of the copy", () => {
    const { container } = render(<CodeBlock code={"read auth.yaml\nedit google.ts"} lineNumbers />);
    const pre = container.querySelector("pre") as HTMLElement;
    expect(pre.className).toContain("bg-surface-well");
    const numbers = [...container.querySelectorAll("[data-line-number]")].map((n) => n.textContent);
    expect(numbers).toEqual(["01", "02"]);
    for (const number of container.querySelectorAll("[data-line-number]")) {
      expect(number.getAttribute("aria-hidden")).toBe("true");
      expect((number as HTMLElement).className).toContain("select-none");
    }
    expect(screen.getByText("read auth.yaml")).toBeTruthy();
  });

  it("has no numbers by default", () => {
    const { container } = render(<CodeBlock code="one line" />);
    expect(container.querySelector("[data-line-number]")).toBeNull();
  });
});

describe("CodeBlock", () => {
  it("shows several lines of code as they are, in mono, scrolling sideways by default", () => {
    render(<CodeBlock code={'{\n  "model": "opus"\n}'} />);
    const code = screen.getByText(/"model": "opus"/).closest("code") as HTMLElement;
    expect(code.textContent).toBe('{\n  "model": "opus"\n}');
    const pre = code.closest("pre") as HTMLElement;
    expect(pre.className).toContain("font-mono");
    expect(pre.className).toContain("whitespace-pre");
    expect(pre.className).toContain("overflow-x-auto");
    expect(pre.className).not.toContain("max-h-96");
    expect(screen.queryByRole("button")).toBeNull();
  });

  it("wraps long lines when asked, and scrolls inside a bounded height", () => {
    render(<CodeBlock code="a long line" wrap height="bounded" />);
    const pre = screen.getByText("a long line").closest("pre") as HTMLElement;
    expect(pre.className).toContain("whitespace-pre-wrap");
    expect(pre.className).toContain("max-h-96");
    expect(pre.className).toContain("overflow-y-auto");
  });

  it("draws its children instead of the plain code, and copies the code", async () => {
    const user = userEvent.setup();
    const writeText = vi.spyOn(navigator.clipboard, "writeText");
    render(
      <CodeBlock code="# Developer" copy copyLabel="Copy the recipe">
        <strong># Developer</strong>
      </CodeBlock>,
    );
    expect(screen.getByText("# Developer").tagName).toBe("STRONG");
    await user.click(screen.getByRole("button", { name: "Copy the recipe" }));
    expect(writeText).toHaveBeenCalledWith("# Developer");
    await waitFor(() => expect(screen.getByRole("button", { name: "Copied" })).toBeTruthy());
  });
});

describe("SidePanel", () => {
  it("is a region named by its label, with the sheet's header, actions, body and close", async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    render(
      <SidePanel
        label="FOGO-2"
        title="Waitlist API"
        description="With the Developer"
        actions={<Button size="sm">Open the pass</Button>}
        onClose={onClose}
      >
        <p>detail</p>
      </SidePanel>,
    );
    const panel = screen.getByRole("region", { name: "FOGO-2" });
    expect(screen.getByRole("heading", { level: 2, name: "Waitlist API" })).toBeTruthy();
    expect(panel.getAttribute("aria-describedby")).toBe(screen.getByText("With the Developer").id);
    expect(screen.getByRole("button", { name: "Open the pass" })).toBeTruthy();
    expect(screen.getByText("detail")).toBeTruthy();
    // Docked in the layout: no dialog, nothing dims the page.
    expect(screen.queryByRole("dialog")).toBeNull();
    await user.click(screen.getByRole("button", { name: "Close" }));
    expect(onClose).toHaveBeenCalledOnce();
  });

  it("puts its title on the page title's line and lets a long title wrap to two lines", () => {
    render(
      <SidePanel
        label="FOGO-1"
        title={<IssueLink issueKey="FOGO-1" title="Landing page hero and pricing copy" wrap />}
        onClose={() => {}}
      >
        detail
      </SidePanel>,
    );
    const heading = screen.getByRole("heading", { level: 2 });
    expect(heading.className).toContain("line-clamp-2");
    expect(heading.className).not.toContain("truncate");
    // As tall as the page's bar with the same hairline: beside a page the two bars run as one.
    const header = heading.closest("[data-panel-header]") as HTMLElement;
    expect(header.className).toContain("min-h-(--fogon-header-height)");
    expect(header.className).toContain("border-line-divider");
    expect(screen.getByText("Landing page hero and pricing copy").className).not.toContain(
      "truncate",
    );
  });

  it("centres the title, with its description under it, in the bar", () => {
    render(
      <SidePanel
        label="FOGO-1"
        title="Waitlist"
        description="On the burner of Developer"
        onClose={() => {}}
      >
        detail
      </SidePanel>,
    );
    const block = screen.getByRole("heading", { level: 2 }).parentElement as HTMLElement;
    expect(block.className).toContain("justify-center");
    expect(within(block).getByText("On the burner of Developer")).toBeTruthy();
  });

  it("shows its bar instead of the title when the body draws the thing itself", () => {
    render(
      <SidePanel
        label="FOGO-2"
        title="FOGO-2 Waitlist API"
        bar={<span>In progress</span>}
        onClose={() => {}}
      >
        <p>the paper ticket</p>
      </SidePanel>,
    );
    // The heading stays for screen readers; the bar shows the status and the close.
    const heading = screen.getByRole("heading", { level: 2, name: "FOGO-2 Waitlist API" });
    expect(heading.closest(".sr-only")).not.toBeNull();
    const header = heading.closest("[data-panel-header]") as HTMLElement;
    expect(within(header).getByText("In progress").closest(".sr-only")).toBeNull();
    expect(within(header).getByRole("button", { name: "Close" })).toBeTruthy();
  });

  it("closes with Escape, unless a layer above it took the key", () => {
    const onClose = vi.fn();
    render(
      <SidePanel label="FOGO-2" title="Waitlist API" onClose={onClose}>
        detail
      </SidePanel>,
    );
    const taken = new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true });
    taken.preventDefault();
    document.dispatchEvent(taken);
    expect(onClose).not.toHaveBeenCalled();
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    expect(onClose).toHaveBeenCalledOnce();
  });

  it("slides in from its edge when it opens", () => {
    render(
      <SidePanel label="FOGO-1" title="Waitlist" onClose={() => {}}>
        detail
      </SidePanel>,
    );
    expect(screen.getByRole("region", { name: "FOGO-1" }).className).toContain("fogon-panel");
  });
});
