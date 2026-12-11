import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { Button, CodeBlock, IssueLink, SidePanel } from "./index.ts";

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
    // The page header's top padding and title row: the two titles share one line across the window.
    const header = heading.closest("[data-panel-header]") as HTMLElement;
    expect(header.className).toContain("pt-6");
    expect((heading.parentElement as HTMLElement).className).toContain(
      "min-h-(--fogon-control-height-lg)",
    );
    expect(screen.getByText("Landing page hero and pricing copy").className).not.toContain(
      "truncate",
    );
  });

  it("keeps the title on the page title's line when a description sits under it", () => {
    const { rerender } = render(
      <SidePanel
        label="FOGO-1"
        title="Waitlist"
        description="On the burner of Developer"
        onClose={() => {}}
      >
        detail
      </SidePanel>,
    );
    const block = () => screen.getByRole("heading", { level: 2 }).parentElement as HTMLElement;
    // Centred against the close button, two lines would lift the title above the page title.
    expect(block().className).toContain("pt-1.5");
    rerender(
      <SidePanel label="FOGO-1" title="Waitlist" onClose={() => {}}>
        detail
      </SidePanel>,
    );
    expect(block().className).not.toContain("pt-1.5");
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
