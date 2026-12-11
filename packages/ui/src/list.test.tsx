import { fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { Button, List, ListGroup, ListRow, ListSkeleton } from "./index.ts";

function Rail({ selected }: { selected?: string }) {
  return (
    <List label="The rail">
      {["FOGO-1", "FOGO-2", "FOGO-3"].map((key) => (
        <ListRow
          key={key}
          title={key}
          href={`/service?issue=${key}`}
          selected={key === selected}
          actions={<Button size="xs">Fire {key}</Button>}
        />
      ))}
    </List>
  );
}

describe("List and ListRow", () => {
  it("is a named list of links, the selected one marked current", () => {
    render(<Rail selected="FOGO-2" />);
    const list = screen.getByRole("list", { name: "The rail" });
    const links = within(list).getAllByRole("link");
    expect(links.map((link) => link.getAttribute("href"))).toEqual([
      "/service?issue=FOGO-1",
      "/service?issue=FOGO-2",
      "/service?issue=FOGO-3",
    ]);
    expect(links[1]?.getAttribute("aria-current")).toBe("true");
    expect(links[0]?.hasAttribute("aria-current")).toBe(false);
  });

  it("keeps the row actions outside the link, so they are not nested controls", () => {
    render(<Rail />);
    const link = screen.getByRole("link", { name: "FOGO-1" });
    expect(within(link).queryByRole("button")).toBeNull();
    expect(screen.getByRole("button", { name: "Fire FOGO-1" })).toBeTruthy();
  });

  it("is one tab stop, and the arrow keys, Home and End move between the rows", async () => {
    const user = userEvent.setup();
    render(
      <>
        <button type="button">before</button>
        <Rail selected="FOGO-2" />
      </>,
    );
    await user.click(screen.getByRole("button", { name: "before" }));
    await user.tab();
    expect(document.activeElement).toBe(screen.getByRole("link", { name: "FOGO-2" }));
    await user.keyboard("{ArrowDown}");
    expect(document.activeElement).toBe(screen.getByRole("link", { name: "FOGO-3" }));
    await user.keyboard("{ArrowDown}");
    expect(document.activeElement).toBe(screen.getByRole("link", { name: "FOGO-3" }));
    await user.keyboard("{Home}");
    expect(document.activeElement).toBe(screen.getByRole("link", { name: "FOGO-1" }));
    await user.keyboard("{End}");
    expect(document.activeElement).toBe(screen.getByRole("link", { name: "FOGO-3" }));
    await user.keyboard("{ArrowUp}");
    expect(document.activeElement).toBe(screen.getByRole("link", { name: "FOGO-2" }));
    const stops = screen.getAllByRole("link").filter((link) => link.tabIndex === 0);
    expect(stops).toHaveLength(1);
  });

  it("reaches a row's actions with the right arrow and comes back with the left one", async () => {
    const user = userEvent.setup();
    render(<Rail />);
    await user.tab();
    expect(document.activeElement).toBe(screen.getByRole("link", { name: "FOGO-1" }));
    expect(screen.getByRole("button", { name: "Fire FOGO-1" }).tabIndex).toBe(-1);
    await user.keyboard("{ArrowRight}");
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Fire FOGO-1" }));
    await user.keyboard("{ArrowLeft}");
    expect(document.activeElement).toBe(screen.getByRole("link", { name: "FOGO-1" }));
    await user.keyboard("{ArrowRight}{ArrowDown}");
    expect(document.activeElement).toBe(screen.getByRole("link", { name: "FOGO-1" }));
  });

  it("is a listbox when it holds a choice: Enter, Space and a click pick a row", async () => {
    const user = userEvent.setup();
    const onValueChange = vi.fn();
    render(
      <List label="Stations" value="developer" onValueChange={onValueChange}>
        <ListRow value="architect" title="Architect" />
        <ListRow value="developer" title="Developer" />
        <ListRow value="ciso" title="CISO" disabled />
      </List>,
    );
    const listbox = screen.getByRole("listbox", { name: "Stations" });
    const options = within(listbox).getAllByRole("option");
    expect(options.map((option) => option.getAttribute("aria-selected"))).toEqual([
      "false",
      "true",
      "false",
    ]);
    await user.tab();
    expect(document.activeElement).toBe(options[1]);
    await user.keyboard("{ArrowUp}");
    expect(document.activeElement).toBe(options[0]);
    await user.keyboard("{Enter}");
    expect(onValueChange).toHaveBeenLastCalledWith("architect");
    await user.keyboard("{ArrowDown}{ArrowDown}");
    // The disabled row is skipped.
    expect(document.activeElement).toBe(options[1]);
    await user.keyboard(" ");
    expect(onValueChange).toHaveBeenLastCalledWith("developer");
    await user.click(options[2] as HTMLElement);
    expect(onValueChange).not.toHaveBeenCalledWith("ciso");
    expect(options[2]?.getAttribute("aria-disabled")).toBe("true");
  });

  it("calls onSelect for a button row", async () => {
    const user = userEvent.setup();
    const onSelect = vi.fn();
    render(
      <List label="Files">
        <ListRow title="src/main.rs" onSelect={onSelect} />
      </List>,
    );
    await user.click(screen.getByRole("button", { name: "src/main.rs" }));
    expect(onSelect).toHaveBeenCalledOnce();
  });

  it("groups rows under a heading that names the group", () => {
    render(
      <List label="Runs">
        <ListGroup title="Today" count={2}>
          <ListRow title="Run 41" />
          <ListRow title="Run 40" />
        </ListGroup>
      </List>,
    );
    const group = screen.getByRole("list", { name: "Today" });
    expect(within(group).getAllByRole("listitem")).toHaveLength(2);
    expect(screen.getByText("2").className).toContain("tabular-nums");
  });

  it("is 32 px tall with one line and 40 px with a second", () => {
    render(
      <List label="Rows">
        <ListRow title="One line" />
        <ListRow title="Two lines" description="the second" />
      </List>,
    );
    const one = screen.getByText("One line").closest("[data-list-row]") as HTMLElement;
    const two = screen.getByText("Two lines").closest("[data-list-row]") as HTMLElement;
    expect(one.className).toContain("h-(--fogon-row-height)");
    expect(two.className).toContain("h-(--fogon-row-height-two-line)");
  });

  it("reads its title at body size (14 px) and its second line one step down (13 px)", () => {
    render(
      <List label="Rows">
        <ListRow title="Developer" description="FOGO-2 · Pricing section" trailing="5m ago" />
      </List>,
    );
    expect(screen.getByText("Developer").className).toContain("text-body");
    expect(screen.getByText("Developer").className).not.toContain("text-body-sm");
    expect(screen.getByText("FOGO-2 · Pricing section").className).toContain("text-body-sm");
    // Metadata stays at label size (12 px), never smaller.
    expect(screen.getByText("5m ago").className).toContain("text-label");
  });
});

describe("ListSkeleton", () => {
  it("holds the shape of loading rows and says it is busy", () => {
    render(<ListSkeleton label="The rail" rows={4} />);
    const list = screen.getByRole("list", { name: "The rail" });
    expect(list.getAttribute("aria-busy")).toBe("true");
    expect(within(list).getAllByRole("listitem")).toHaveLength(4);
  });
});

describe("ListRow highlightKey", () => {
  const row = (state: string) => (
    <List label="Burners">
      <ListRow title="Developer" trailing={state} highlightKey={state} />
    </List>
  );

  it("marks the row that just changed, not the row that just appeared", () => {
    const { rerender } = render(row("idle"));
    const item = () => screen.getByRole("listitem");
    expect(item().hasAttribute("data-changed")).toBe(false);
    rerender(row("cooking"));
    expect(item().getAttribute("data-changed")).toBe("1");
    expect(item().className).toContain("fogon-row-changed");
    // A second change restarts the fill (the other keyframes name), and the fill clears when it ends.
    rerender(row("waiting"));
    expect(item().getAttribute("data-changed")).toBe("2");
    // jsdom has no CSS animations, so React listens for the WebKit-prefixed event name.
    fireEvent(item(), new Event("webkitAnimationEnd", { bubbles: true }));
    expect(item().hasAttribute("data-changed")).toBe(false);
  });

  it("stays quiet when the key is the same", () => {
    const { rerender } = render(row("idle"));
    rerender(row("idle"));
    expect(screen.getByRole("listitem").hasAttribute("data-changed")).toBe(false);
  });
});
