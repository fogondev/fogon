import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { Card, Chip, EmptyState, FieldHint, InlineCode, Notice } from "./index.ts";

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
