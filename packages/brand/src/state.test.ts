import { describe, expect, it } from "vitest";
import {
  type EmberState,
  faceForState,
  type KitchenEmberInput,
  kitchenEmberState,
  type StationState,
  stationEmberFace,
  stationEmberState,
} from "./index.ts";

const quiet: KitchenEmberInput = { task_blocked: false, waiting_at_pass: false, agents_active: 0 };
const NOW = 1_000_000;

describe("kitchenEmberState", () => {
  const rows: [string, KitchenEmberInput, number | null, boolean, EmberState][] = [
    ["nothing happening is idle", quiet, null, false, "idle"],
    ["an active agent is working", { ...quiet, agents_active: 2 }, null, false, "working"],
    [
      "something at the pass is waiting",
      { ...quiet, waiting_at_pass: true },
      null,
      false,
      "waiting",
    ],
    ["a blocked task is blocked", { ...quiet, task_blocked: true }, null, false, "blocked"],
    [
      "blocked beats waiting and working",
      { task_blocked: true, waiting_at_pass: true, agents_active: 3 },
      null,
      false,
      "blocked",
    ],
    [
      "waiting beats working",
      { ...quiet, waiting_at_pass: true, agents_active: 3 },
      null,
      false,
      "waiting",
    ],
    ["a focused composer is listening", quiet, null, true, "listening"],
    ["listening beats working", { ...quiet, agents_active: 1 }, null, true, "listening"],
    ["listening beats blocked", { ...quiet, task_blocked: true }, null, true, "listening"],
    ["shipped just now", quiet, NOW, false, "shipped"],
    ["shipped beats blocked", { ...quiet, task_blocked: true }, NOW - 100, false, "shipped"],
    ["shipped beats listening", quiet, NOW - 100, true, "shipped"],
    ["shipped 2.999 s ago still shows", quiet, NOW - 2999, false, "shipped"],
  ];

  it.each(rows)("%s", (_name, state, shippedAt, focused, expected) => {
    expect(kitchenEmberState(state, shippedAt, NOW, focused)).toBe(expected);
  });

  it("stops showing shipped after 3 seconds", () => {
    expect(kitchenEmberState(quiet, NOW - 3000, NOW, false)).toBe("idle");
    expect(kitchenEmberState({ ...quiet, agents_active: 1 }, NOW - 5000, NOW, false)).toBe(
      "working",
    );
  });

  it("ignores a shipped time in the future", () => {
    expect(kitchenEmberState(quiet, NOW + 1, NOW, false)).toBe("idle");
  });
});

describe("stationEmberState", () => {
  const rows: [StationState, EmberState][] = [
    ["cooking", "working"],
    ["listening", "listening"],
    ["waiting_on_you", "waiting"],
    ["handed_off", "idle"],
    ["idle", "idle"],
  ];
  it.each(rows)("%s is %s", (state, expected) => {
    expect(stationEmberState(state)).toBe(expected);
  });
});

describe("faces", () => {
  it("maps the six states to the six faces", () => {
    expect(faceForState("idle")).toBe("sleepy");
    expect(faceForState("working")).toBe("focused");
    expect(faceForState("waiting")).toBe("curious");
    expect(faceForState("shipped")).toBe("happy");
    expect(faceForState("blocked")).toBe("worried");
    expect(faceForState("listening")).toBe("neutral");
  });

  it("a station that handed off wears its resting face; a working one the face of its state", () => {
    expect(stationEmberFace("handed_off", "architecture")).toBe("curious");
    expect(stationEmberFace("handed_off", "frontend")).toBe("focused");
    expect(stationEmberFace("handed_off", "security")).toBe("focused");
    expect(stationEmberFace("handed_off", "infra")).toBe("neutral");
    expect(stationEmberFace("handed_off", "agent")).toBe("neutral");
    expect(stationEmberFace("handed_off", "qa")).toBe("neutral");
    expect(stationEmberFace("cooking", "architecture")).toBe("focused");
    expect(stationEmberFace("idle", "architecture")).toBe("sleepy");
  });
});
