import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { Card, Chip, EmptyState, FieldHint, InlineCode, Notice, TAG_TONES, Tag } from "./index.ts";

describe("Chip", () => {
  it("never wraps inside itself and never shrinks", () => {
    render(<Chip>claude-code</Chip>);
    const chip = screen.getByText("claude-code");
    expect(chip.className).toContain("whitespace-nowrap");
    expect(chip.className).toContain("shrink-0");
  });

  it("has a small size, with proportional figures so a hyphen stays tight", () => {
    render(<Chip size="sm">claude-code</Chip>);
    const chip = screen.getByText("claude-code");
    expect(chip.className).toContain("h-5");
    // Inter's tabular figures give the hyphen a figure's width: `claude - code`. A row's trailing slot sets them,
    // and they inherit, so the chip resets them.
    expect(chip.className).not.toContain("tabular-nums");
    expect(chip.className).toContain("normal-nums");
  });
});

describe("Tag", () => {
  it("is a mono chip for a path, a glob or a command, on a small radius, never wrapping", () => {
    render(<Tag>.fogon/reviews/**</Tag>);
    const tag = screen.getByText(".fogon/reviews/**");
    for (const name of [
      "font-mono",
      "rounded-tag",
      "whitespace-nowrap",
      "shrink-0",
      "text-label",
    ]) {
      expect(tag.className).toContain(name);
    }
    expect(tag.className).toContain("bg-surface-card");
  });

  it("burns hot for what can write, and wears a role's tint and edge for what a station asks", () => {
    const { rerender } = render(<Tag tone="hot">src/**</Tag>);
    let tag = screen.getByText("src/**");
    expect(tag.className).toContain("bg-fire-tint");
    expect(tag.className).toContain("border-line-hot");
    expect(tag.className).toContain("text-fire-highlight");
    rerender(
      <Tag tone="role" station="chief-of-staff">
        asks: chief-of-staff
      </Tag>,
    );
    tag = screen.getByText("asks: chief-of-staff");
    expect(tag.className).toContain("bg-role-chief-of-staff/10");
    expect(tag.className).toContain("border-role-chief-of-staff/28");
    expect(tag.className).toContain("text-role-chief-of-staff");
    expect(TAG_TONES).toEqual(["neutral", "hot", "role"]);
  });
});

describe("FieldHint", () => {
  it("is a quiet line under a field, not an error", () => {
    render(<FieldHint id="comment-hint">A comment is required.</FieldHint>);
    const hint = screen.getByText("A comment is required.");
    expect(hint.id).toBe("comment-hint");
    expect(hint.className).toContain("text-ink-faint");
    expect(hint.className).not.toContain("text-status-failed");
  });
});

describe("Card", () => {
  it("is a flat container with a padding step", () => {
    const { container } = render(
      <>
        <Card>md</Card>
        <Card padding="sm">sm</Card>
        <Card padding="none">none</Card>
      </>,
    );
    const [md, sm, none] = [...container.children] as HTMLElement[];
    expect(md?.className).toContain("p-4");
    expect(sm?.className).toContain("p-3");
    expect(none?.className).toContain("p-0");
    expect(md?.className).not.toContain("shadow");
  });

  it("has a panel look for grid and aside cards, and a selected look with a Flame edge", () => {
    const { container } = render(
      <>
        <Card variant="panel">burner</Card>
        <Card variant="panel" selected>
          picked
        </Card>
      </>,
    );
    const [panel, picked] = [...container.children] as HTMLElement[];
    expect(panel?.className).toContain("rounded-panel");
    expect(panel?.className).not.toContain("rounded-card");
    expect(panel?.dataset.selected).toBeUndefined();
    expect(picked?.className).toContain("bg-surface-raised");
    expect(picked?.className).toContain("border-primary");
    expect(picked?.dataset.selected).toBe("true");
  });

  it("insets a list by 4 px, so its rows' hover fill keeps an edge", () => {
    const { container } = render(<Card padding="list">rows</Card>);
    expect((container.firstElementChild as HTMLElement).className).toContain("p-1");
  });
});

describe("EmptyState", () => {
  it("is compact and borderless inside a section by default", () => {
    const { container } = render(<EmptyState title="No runs yet" />);
    const state = container.firstElementChild as HTMLElement;
    expect(state.dataset.variant).toBe("inline");
    expect(state.className).not.toContain("border-dashed");
  });

  it("centers itself in the page with its picture and its one action", () => {
    const { container } = render(
      <EmptyState
        variant="page"
        media={<span data-testid="ember" />}
        title="No projects yet"
        description="Open a folder."
        action={<button type="button">Open a folder</button>}
      />,
    );
    const state = container.firstElementChild as HTMLElement;
    expect(state.dataset.variant).toBe("page");
    expect(state.className).toContain("flex-1");
    expect(state.className).toContain("justify-center");
    expect(screen.getByTestId("ember")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Open a folder" })).toBeTruthy();
  });
});

describe("InlineCode and Notice", () => {
  it("draws text between backticks as code, without the backticks", () => {
    const { container } = render(<InlineCode text="Install `gh`, then run `gh auth login`." />);
    const codes = [...container.querySelectorAll("code")].map((code) => code.textContent);
    expect(codes).toEqual(["gh", "gh auth login"]);
    expect(container.textContent).toBe("Install gh, then run gh auth login.");
  });

  it("leaves text without backticks alone", () => {
    const { container } = render(<InlineCode text="Try again in a minute." />);
    expect(container.querySelector("code")).toBeNull();
    expect(container.textContent).toBe("Try again in a minute.");
  });

  it("renders the inline code of a notice's title and text", () => {
    render(<Notice title="`gh` is signed out of GitHub">Sign in with `gh auth login`.</Notice>);
    const alert = screen.getByRole("alert");
    expect([...alert.querySelectorAll("code")].map((code) => code.textContent)).toEqual([
      "gh",
      "gh auth login",
    ]);
    expect(alert.textContent).not.toContain("`");
  });
});
