import { describe, expect, it } from "vitest";
import { kitchenPill } from "./kitchen-pill.ts";

const state = (agents_active: number) => ({
  agents_active,
  waiting_at_pass: false,
  task_blocked: false,
  stations: [],
});

describe("kitchenPill", () => {
  it("says the kitchen is hot with the burners on while stations cook", () => {
    expect(kitchenPill(state(4), true)).toEqual({
      status: "cooking",
      text: "Kitchen is hot · 4 burners on",
    });
    expect(kitchenPill(state(1), true)?.text).toBe("Kitchen is hot · 1 burner on");
  });

  it("says the kitchen is quiet when no station cooks, even with an order up", () => {
    expect(kitchenPill({ ...state(0), waiting_at_pass: true }, true)).toEqual({
      status: "idle",
      text: "Kitchen is quiet",
    });
  });

  it("says the kitchen is closed while fogond is not open, whatever it last served", () => {
    expect(kitchenPill(state(3), false)).toEqual({ status: "idle", text: "Kitchen closed" });
    expect(kitchenPill(undefined, false)?.text).toBe("Kitchen closed");
  });

  it("shows no pill while the state loads", () => {
    expect(kitchenPill(undefined, true)).toBeNull();
  });
});
