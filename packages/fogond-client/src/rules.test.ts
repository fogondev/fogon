import { describe, expect, it } from "vitest";
import { type CacheEffect, cacheEffects, type FogondEvent, SHAPE_MISMATCH } from "./rules.ts";

const ev = (type: FogondEvent["type"], data: unknown): FogondEvent => ({
  id: "a1b2c3d4-1",
  type,
  data,
});
const issue = { key: "FOGO-1", title: null };
const keysOf = (effects: CacheEffect[]) =>
  effects.map((e) =>
    e.kind === "collector" ? `collector:${e.message}` : e.key.slice(1).join("/"),
  );
const update = (effects: CacheEffect[], i = 0) => {
  const e = effects[i];
  if (e?.kind !== "update") {
    throw new Error("not an update");
  }
  return e.update;
};

describe("the event → cache rules (AC23)", () => {
  it.each([
    ["hello", {}, [""]],
    ["resync", {}, [""]],
    ["station.changed", {}, ["service", "activity"]],
    ["run.started", {}, ["service", "activity", "stats"]],
    ["run.finished", {}, ["service", "activity", "stats"]],
    ["issue.added", { issue }, ["service", "activity", "pass/FOGO-1"]],
    ["issue.status_changed", { issue }, ["service", "activity", "pass/FOGO-1"]],
    ["issue.sent_back", { issue }, ["service", "activity", "pass/FOGO-1"]],
    ["ticket.fired", { issue }, ["service", "activity", "pass/FOGO-1"]],
    ["pr.shipped", { issue }, ["pass/FOGO-1", "service", "activity"]],
    ["pass.changed", { issue }, ["pass/FOGO-1", "service"]],
    ["memory.decided", {}, ["pass", "memory-proposals"]],
    ["approval.created", {}, ["approvals", "chat-messages"]],
    ["approval.decided", {}, ["approvals", "chat-messages"]],
    ["collector.failed", { message: "boom" }, ["collector:boom"]],
    ["collector.recovered", {}, ["collector:null"]],
  ] as const)("%s", (type, data, expected) => {
    const got = keysOf(cacheEffects(ev(type, data)));
    expect(got).toEqual(expected.map((k) => (k === "" ? "" : k)));
  });

  it("hello with a new epoch also clears the collector banner", () => {
    const hello = ev("hello", { epoch: "b" });
    expect(cacheEffects(hello, { previousEpoch: "a" })).toContainEqual({
      kind: "collector",
      message: null,
    });
    expect(cacheEffects(hello, { previousEpoch: "b" })).toHaveLength(1);
  });

  it("sets the kitchen state and refetches the projects, the sync plan and the chats (a sync changes the roster)", () => {
    const data = { open: true };
    expect(cacheEffects(ev("kitchen.changed", data))).toEqual([
      { kind: "set", key: ["fogond", "kitchen-state"], data },
      { kind: "invalidate", key: ["fogond", "projects"] },
      { kind: "invalidate", key: ["fogond", "sync-plan"] },
      { kind: "invalidate", key: ["fogond", "chat"] },
    ]);
  });

  it("falls back to the whole pass prefix for an invalid issue key", () => {
    const effects = cacheEffects(ev("pass.changed", { issue: { key: "../x" } }));
    expect(effects[0]).toEqual({ kind: "invalidate", key: ["fogond", "pass"] });
  });

  it("refetches everything for a known event with missing fields", () => {
    for (const type of ["chat.message", "chat.cos_state", "collector.failed"] as const) {
      expect(cacheEffects(ev(type, {}))).toEqual([{ kind: "invalidate", key: ["fogond"] }]);
    }
    expect(cacheEffects(ev("pass.changed", null))).toEqual([
      { kind: "invalidate", key: ["fogond"] },
    ]);
  });
});

describe("chat events", () => {
  const msg = (id: string, at: string, author = "human", quick = false, source = "chat") => ({
    id,
    at,
    source,
    author,
    quick_actions: quick ? [{ label: "go" }] : [],
  });
  const cached = (messages: unknown[]) => ({ pages: [{ messages }, { messages: [] }] });
  type Cached = ReturnType<typeof cached>;
  const ids = (c: unknown) => (c as Cached).pages[0]?.messages.map((m) => (m as { id: string }).id);

  it("replaces a message with the same id", () => {
    const m = { ...msg("chat:1", "2026-01-01T00:00:00Z"), text: "new" };
    const fn = update(cacheEffects(ev("chat.message", { project: "p", message: m })));
    const next = fn(cached([msg("chat:1", "2026-01-01T00:00:00Z")]));
    expect(ids(next)).toEqual(["chat:1"]);
    expect((next as Cached).pages[0]?.messages[0]).toEqual(m);
  });

  it("inserts at its place by at, source and id; appends when newest", () => {
    const old = cached([
      msg("chat:1", "2026-01-01T00:00:01Z"),
      msg("chat:3", "2026-01-01T00:00:03Z"),
    ]);
    const mid = msg("chat:2", "2026-01-01T00:00:02Z");
    expect(
      ids(update(cacheEffects(ev("chat.message", { project: "p", message: mid })))(old)),
    ).toEqual(["chat:1", "chat:2", "chat:3"]);
    const same = msg("fogond:1", "2026-01-01T00:00:03Z", "fogond", false, "fogond");
    expect(
      ids(update(cacheEffects(ev("chat.message", { project: "p", message: same })))(old)),
    ).toEqual(["chat:1", "chat:3", "fogond:1"]);
  });

  it("clears older chips when a new chief_of_staff message arrives", () => {
    const old = cached([msg("chat:1", "2026-01-01T00:00:01Z", "chief_of_staff", true)]);
    const m = msg("chat:2", "2026-01-01T00:00:02Z", "chief_of_staff", true);
    const next = update(cacheEffects(ev("chat.message", { project: "p", message: m })))(
      old,
    ) as Cached;
    expect(next.pages[0]?.messages).toMatchObject([
      { quick_actions: [] },
      { quick_actions: [{ label: "go" }] },
    ]);
  });

  it("leaves no cached data alone", () => {
    const m = msg("chat:2", "2026-01-01T00:00:02Z");
    expect(
      update(cacheEffects(ev("chat.message", { project: "p", message: m })))(undefined),
    ).toBeUndefined();
  });

  it("sets quick actions on a message, clears older ones, and ignores unknown ids", () => {
    const old = cached([
      msg("chat:1", "2026-01-01T00:00:01Z", "chief_of_staff", true),
      msg("chat:2", "2026-01-01T00:00:02Z", "chief_of_staff"),
    ]);
    const fn = update(
      cacheEffects(
        ev("chat.quick_actions", {
          project: "p",
          message_id: "chat:2",
          quick_actions: [{ label: "a" }],
        }),
      ),
    );
    expect((fn(old) as Cached).pages[0]?.messages).toMatchObject([
      { quick_actions: [] },
      { quick_actions: [{ label: "a" }] },
    ]);
    const unknown = update(
      cacheEffects(
        ev("chat.quick_actions", { project: "p", message_id: "nope", quick_actions: [] }),
      ),
    );
    expect(unknown(old)).toBe(old);
    expect(unknown(undefined)).toBeUndefined();
    expect(unknown({})).toBe(SHAPE_MISMATCH);
  });

  it("sets cos_state when the session is cached", () => {
    const fn = update(cacheEffects(ev("chat.cos_state", { project: "p", cos_state: "thinking" })));
    expect(fn({ project: "p", cos_state: "idle" })).toEqual({
      project: "p",
      cos_state: "thinking",
    });
    expect(fn(undefined)).toBeUndefined();
    expect(fn(3)).toBe(SHAPE_MISMATCH);
  });
});
