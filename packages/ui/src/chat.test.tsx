import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { AnswerOption, Bubble, ProposalCard, QuickReply, TokenBudget } from "./chat.tsx";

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

describe("ProposalCard", () => {
  it("shows the proposal's words and criteria, and the person's choices while it is pending", async () => {
    const confirm = vi.fn();
    render(
      <ProposalCard
        title="Add a retry"
        description="The sync gives up on the first error."
        criteria={["it retries three times", "it logs each retry"]}
        state="pending"
        actions={
          <button type="button" onClick={confirm}>
            Confirm
          </button>
        }
        outcome="never shown while pending"
      />,
    );
    const card = screen.getByRole("region", { name: "Proposed ticket: Add a retry" });
    expect(card.getAttribute("data-proposal")).toBe("pending");
    expect(card.className).toContain("border-fire-flame");
    expect(screen.getByText("Waiting for you")).toBeTruthy();
    expect(screen.getByText("it retries three times")).toBeTruthy();
    expect(screen.getByText("The sync gives up on the first error.")).toBeTruthy();
    expect(screen.queryByText("never shown while pending")).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Confirm" }));
    expect(confirm).toHaveBeenCalledOnce();
  });

  it("drops the choices once decided and shows what came of it", () => {
    render(
      <ProposalCard
        title="Add a retry"
        criteria={["it works"]}
        state="confirmed"
        actions={<button type="button">Confirm</button>}
        outcome="Created FOGO-7"
      />,
    );
    expect(screen.queryByRole("button", { name: "Confirm" })).toBeNull();
    expect(screen.getByText("Confirmed")).toBeTruthy();
    expect(screen.getByText("Created FOGO-7")).toBeTruthy();
    expect(screen.getByRole("region").className).not.toContain("border-fire-flame");
  });

  it("says a rejected proposal was rejected", () => {
    render(
      <ProposalCard title="Nope" criteria={["x"]} state="rejected" outcome="Nothing was created" />,
    );
    expect(screen.getByText("Rejected")).toBeTruthy();
    expect(screen.getByText("Nothing was created")).toBeTruthy();
  });
});

describe("TokenBudget", () => {
  it("reads what was spent of the budget, with the bar's proportion", () => {
    render(<TokenBudget spent={50_000} budget={200_000} />);
    const meter = screen.getByRole("meter", { name: "Token budget" });
    expect(meter.getAttribute("aria-valuetext")).toBe("50k of 200k tokens");
    expect(meter.getAttribute("aria-valuenow")).toBe("50000");
    expect(meter.getAttribute("data-exhausted")).toBe("false");
    expect(meter.querySelector("[style]")?.getAttribute("style")).toContain("width: 25%");
  });

  it("turns to the failure ink once the budget is spent and never overflows the bar", () => {
    render(<TokenBudget spent={250_000} budget={200_000} />);
    const meter = screen.getByRole("meter");
    expect(meter.getAttribute("data-exhausted")).toBe("true");
    expect(meter.getAttribute("aria-valuenow")).toBe("200000");
    const bar = meter.querySelector("[style]");
    expect(bar?.className).toContain("bg-status-failed");
    expect(bar?.getAttribute("style")).toContain("width: 100%");
  });
});
