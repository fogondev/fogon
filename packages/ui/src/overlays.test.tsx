import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { Button, Disclosure, Menu, Sheet } from "./index.ts";

describe("Sheet", () => {
  it("is a dialog named by its title, with its actions and body", () => {
    render(
      <Sheet
        open
        onOpenChange={() => {}}
        title="FOGO-2"
        description="Landing page hero"
        actions={<Button>Open the pass</Button>}
      >
        <p>runs</p>
      </Sheet>,
    );
    const sheet = screen.getByRole("dialog", { name: "FOGO-2" });
    expect(sheet.textContent).toContain("Landing page hero");
    expect(screen.getByRole("button", { name: "Open the pass" })).toBeTruthy();
    expect(screen.getByText("runs")).toBeTruthy();
  });

  it("takes the focus itself when it opens, not its first action", () => {
    render(
      <Sheet open onOpenChange={() => {}} title="FOGO-2" actions={<Button>Open the pass</Button>}>
        body
      </Sheet>,
    );
    expect(document.activeElement).toBe(screen.getByRole("dialog", { name: "FOGO-2" }));
  });

  it("closes with Escape and with its close button", async () => {
    const user = userEvent.setup();
    const onOpenChange = vi.fn();
    render(
      <Sheet open onOpenChange={onOpenChange} title="FOGO-2">
        body
      </Sheet>,
    );
    await user.keyboard("{Escape}");
    expect(onOpenChange).toHaveBeenLastCalledWith(false);
    onOpenChange.mockClear();
    await user.click(screen.getByRole("button", { name: "Close" }));
    expect(onOpenChange).toHaveBeenLastCalledWith(false);
  });

  it("stays open beside the page when it is not modal: a click on the page does not close it", async () => {
    const user = userEvent.setup();
    const onOpenChange = vi.fn();
    render(
      <>
        <button type="button">FOGO-3 row</button>
        <Sheet open modal={false} onOpenChange={onOpenChange} title="FOGO-2">
          body
        </Sheet>
      </>,
    );
    expect(document.querySelector("[data-sheet-overlay]")).toBeNull();
    await user.click(screen.getByRole("button", { name: "FOGO-3 row" }));
    expect(onOpenChange).not.toHaveBeenCalled();
    expect(screen.getByRole("dialog", { name: "FOGO-2" })).toBeTruthy();
  });
});

describe("Disclosure", () => {
  it("hides its content until its button is pressed, and says so", async () => {
    const user = userEvent.setup();
    render(
      <Disclosure title="Advanced">
        <p>Personality knobs</p>
      </Disclosure>,
    );
    const button = screen.getByRole("button", { name: "Advanced" });
    expect(button.getAttribute("aria-expanded")).toBe("false");
    expect(screen.queryByText("Personality knobs")).toBeNull();
    await user.click(button);
    expect(button.getAttribute("aria-expanded")).toBe("true");
    expect(screen.getByText("Personality knobs")).toBeTruthy();
  });

  it("can start open", () => {
    render(
      <Disclosure title="Advanced" defaultOpen>
        <p>Personality knobs</p>
      </Disclosure>,
    );
    expect(screen.getByRole("button", { name: "Advanced" }).getAttribute("aria-expanded")).toBe(
      "true",
    );
    expect(screen.getByText("Personality knobs")).toBeTruthy();
  });
});

describe("Menu", () => {
  it("opens from its named trigger and runs the picked item", async () => {
    const user = userEvent.setup();
    const onCopy = vi.fn();
    const onRemove = vi.fn();
    render(
      <Menu
        label="More actions for FOGO-2"
        items={[
          { label: "Copy the key", onSelect: onCopy, shortcut: ["⌘", "C"] },
          { type: "separator" },
          { label: "Remove", onSelect: onRemove },
          { label: "Archive", disabled: true },
        ]}
      />,
    );
    const trigger = screen.getByRole("button", { name: "More actions for FOGO-2" });
    await user.click(trigger);
    const menu = await screen.findByRole("menu");
    expect(menu).toBeTruthy();
    const items = screen.getAllByRole("menuitem");
    expect(items.map((item) => item.textContent)).toEqual(["Copy the key⌘C", "Remove", "Archive"]);
    expect(items[2]?.getAttribute("aria-disabled")).toBe("true");
    expect(screen.getByRole("separator")).toBeTruthy();
    await user.click(screen.getByRole("menuitem", { name: /Remove/ }));
    expect(onRemove).toHaveBeenCalledOnce();
    expect(onCopy).not.toHaveBeenCalled();
    await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
  });

  it("opens from the keyboard and moves with the arrows", async () => {
    const user = userEvent.setup();
    render(
      <Menu
        label="More"
        items={[
          { label: "First", onSelect: () => {} },
          { label: "Second", onSelect: () => {} },
        ]}
      />,
    );
    await user.tab();
    await user.keyboard("{Enter}");
    await screen.findByRole("menu");
    await user.keyboard("{ArrowDown}");
    await waitFor(() =>
      expect(document.activeElement).toBe(screen.getByRole("menuitem", { name: "Second" })),
    );
  });
});
