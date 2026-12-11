import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { AnswerOption, Bubble, QuickReply } from "./chat.tsx";

afterEach(cleanup);

describe("Bubble", () => {
  it("draws the human's message in the bubble fill with the tail at the bottom right", () => {
    render(<Bubble>Add Google sign-in</Bubble>);
    const bubble = screen.getByText("Add Google sign-in");
    expect(bubble.hasAttribute("data-bubble")).toBe(true);
    expect(bubble.className).toContain("bg-surface-bubble");
    expect(bubble.className).toContain("rounded-card");
    expect(bubble.className).toContain("rounded-br-sm");
    expect(bubble.className).toContain("text-body-lg");
  });
});

describe("AnswerOption", () => {
  it("is a button tinted with the fire that answers on click", async () => {
    const onClick = vi.fn();
    render(<AnswerOption onClick={onClick}>Everyone</AnswerOption>);
    const option = screen.getByRole("button", { name: "Everyone" });
    expect(option.getAttribute("type")).toBe("button");
    expect(option.className).toContain("border-fire-flame");
    expect(option.className).toContain("bg-fire-tint");
    expect(option.className).toContain("text-fire-highlight");
    await userEvent.click(option);
    expect(onClick).toHaveBeenCalledOnce();
  });

  it("does not answer while disabled", async () => {
    const onClick = vi.fn();
    render(
      <AnswerOption disabled onClick={onClick}>
        Everyone
      </AnswerOption>,
    );
    await userEvent.click(screen.getByRole("button", { name: "Everyone" }));
    expect(onClick).not.toHaveBeenCalled();
  });
});

describe("QuickReply", () => {
  it("is a quiet outline pill", () => {
    render(<QuickReply>Summarize yesterday</QuickReply>);
    const reply = screen.getByRole("button", { name: "Summarize yesterday" });
    expect(reply.className).toContain("rounded-full");
    expect(reply.className).toContain("border-line-control");
    expect(reply.className).not.toContain("fire");
  });
});
