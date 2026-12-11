import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { CodeSnippet, KeyValue, StatCard, Timeline } from "./index.ts";

describe("StatCard", () => {
  it("pairs a label with its value, tabular, and an optional hint and delta", () => {
    render(
      <StatCard
        label="Cost"
        value="$1.36"
        hint="7 days"
        delta={{ label: "+12%", tone: "negative" }}
      />,
    );
    const term = screen.getByText("Cost");
    expect(term.tagName).toBe("DT");
    const value = screen.getByText("$1.36");
    expect(value.tagName).toBe("DD");
    expect(value.className).toContain("tabular-nums");
    expect(screen.getByText("7 days")).toBeTruthy();
    expect(screen.getByText("+12%").className).toContain("text-status-failed");
  });
});

describe("KeyValue", () => {
  it("is a definition list in order, with hints under their labels", () => {
    render(
      <KeyValue
        items={[
          { label: "Provider", value: "claude-code" },
          { label: "Autonomy", value: "Default", hint: "How far it goes without asking" },
        ]}
      />,
    );
    const terms = screen.getAllByRole("term").map((term) => term.textContent);
    expect(terms).toEqual(["Provider", "AutonomyHow far it goes without asking"]);
    const values = screen.getAllByRole("definition").map((value) => value.textContent);
    expect(values).toEqual(["claude-code", "Default"]);
  });

  it("lays out label beside value in rows, or stacked in a grid", () => {
    const { container, rerender } = render(
      <KeyValue items={[{ label: "Runtime", value: "host" }]} />,
    );
    expect((container.firstElementChild as HTMLElement).dataset.layout).toBe("rows");
    rerender(<KeyValue layout="grid" items={[{ label: "Runtime", value: "host" }]} />);
    expect((container.firstElementChild as HTMLElement).dataset.layout).toBe("grid");
  });
});

describe("CodeSnippet", () => {
  it("shows the command in mono and copies it", async () => {
    const user = userEvent.setup();
    const writeText = vi.spyOn(navigator.clipboard, "writeText");
    const onCopy = vi.fn();
    render(<CodeSnippet code="gh auth login" onCopy={onCopy} />);
    expect(screen.getByText("gh auth login").closest("code")?.className).toContain("font-mono");
    await user.click(screen.getByRole("button", { name: "Copy" }));
    expect(writeText).toHaveBeenCalledWith("gh auth login");
    expect(onCopy).toHaveBeenCalledOnce();
    await waitFor(() => expect(screen.getByRole("status").textContent).toBe("Copied"));
    expect(screen.getByRole("button", { name: "Copied" })).toBeTruthy();
  });
});

describe("Timeline", () => {
  it("lists the events in order with their time, actor, text and object", () => {
    render(
      <Timeline
        timeZone="UTC"
        items={[
          {
            id: "1",
            at: "2026-12-10T17:01:00Z",
            actor: "Developer",
            text: "Ran",
            object: "pnpm --filter site test",
          },
          {
            id: "2",
            at: "2026-12-10T17:04:00Z",
            actor: "Developer",
            text: "Edited",
            object: "site/src/components/Hero.astro",
            objectKind: "path",
          },
        ]}
      />,
    );
    const items = within(screen.getByRole("list")).getAllByRole("listitem");
    expect(items).toHaveLength(2);
    expect(within(items[0] as HTMLElement).getByText("5:01 PM").tagName).toBe("TIME");
    expect(
      within(items[0] as HTMLElement).getByText("pnpm --filter site test").className,
    ).toContain("font-mono");
    // A path keeps its end (the file name) when it is cut.
    const path = within(items[1] as HTMLElement).getByText("site/src/components/Hero.astro");
    expect(path.closest("[dir='rtl']")).not.toBeNull();
  });
});
