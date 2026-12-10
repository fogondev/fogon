/** The event → cache rules (FOGO-157): one pure function returning effects the app applies to TanStack Query. */
import type { components } from "./generated/fogond.ts";
import { keys, type QueryKey } from "./keys.ts";
import { isIssueKey } from "./paths.ts";

/** The contract's `Event.type` values. */
export type KnownEventType = components["schemas"]["Event"]["type"];

/** An event the stream loop accepted. */
export interface FogondEvent {
  id: string;
  type: KnownEventType;
  data: unknown;
}

/** What the app does to the cache. */
export type CacheEffect =
  | { kind: "invalidate"; key: QueryKey }
  | { kind: "set"; key: QueryKey; data: unknown }
  | { kind: "update"; key: QueryKey; update: (old: unknown) => unknown }
  | { kind: "collector"; message: string | null };

/** The most lines kept in an open action log (N4). */
export const MAX_ACTION_LINES = 2000;
/** The lines a line card shows. */
const CARD_LINES = 3;

type Obj = Record<string, unknown>;
type Line = { seq: number };
type Msg = { id: string; at: string; source: string; author: string; quick_actions: unknown };

const isObj = (v: unknown): v is Obj => typeof v === "object" && v !== null && !Array.isArray(v);
const isStr = (v: unknown): v is string => typeof v === "string";
const isLine = (v: unknown): v is Line => isObj(v) && typeof v.seq === "number";
const isMsg = (v: unknown): v is Msg =>
  isObj(v) && isStr(v.id) && isStr(v.at) && isStr(v.source) && isStr(v.author);

const SOURCE_ORDER: Record<string, number> = { chat: 0, issue: 1, fogond: 2 };
const everything: CacheEffect[] = [{ kind: "invalidate", key: keys.all }];
const inv = (key: QueryKey): CacheEffect => ({ kind: "invalidate", key });

function issueKey(data: Obj): string | undefined {
  const issue = data.issue;
  return isObj(issue) && isStr(issue.key) && isIssueKey(issue.key) ? issue.key : undefined;
}

function passKey(data: Obj): CacheEffect {
  const key = issueKey(data);
  return inv(key === undefined ? ["fogond", "pass"] : keys.pass(key));
}

/**
 * Returned by an `update` function for cached data of an unexpected shape: the app keeps the old value and
 * invalidates the key.
 */
export const SHAPE_MISMATCH = Symbol("shape mismatch");

function stationAction(d: Obj): CacheEffect[] {
  if (!isStr(d.agent) || !isStr(d.run) || !isLine(d.line)) {
    return everything;
  }
  const { agent, run, line } = d as { agent: string; run: string; line: Line };
  return [
    {
      kind: "update",
      key: keys.line(),
      update: (old) => {
        if (old === undefined) {
          return old;
        }
        if (!isObj(old) || !Array.isArray(old.stations)) {
          return SHAPE_MISMATCH;
        }
        return {
          ...old,
          stations: old.stations.map((card: unknown) => {
            if (!isObj(card) || card.agent !== agent || !Array.isArray(card.last_actions)) {
              return card;
            }
            if (card.last_actions.some((l) => isLine(l) && l.seq === line.seq)) {
              return card;
            }
            return { ...card, last_actions: [...card.last_actions, line].slice(-CARD_LINES) };
          }),
        };
      },
    },
    {
      kind: "update",
      key: ["fogond", "line-actions", agent],
      update: (old) => {
        if (old === undefined) {
          return old;
        }
        if (!isObj(old) || !Array.isArray(old.actions)) {
          return SHAPE_MISMATCH;
        }
        if (old.run !== run) {
          return old;
        }
        const last = old.actions.at(-1);
        if (isLine(last) && last.seq >= line.seq) {
          return old;
        }
        return { ...old, actions: [...old.actions, line].slice(-MAX_ACTION_LINES) };
      },
    },
  ];
}

function compare(a: Msg, b: Msg): number {
  if (a.at !== b.at) {
    return a.at < b.at ? -1 : 1;
  }
  const sa = SOURCE_ORDER[a.source] ?? 3;
  const sb = SOURCE_ORDER[b.source] ?? 3;
  if (sa !== sb) {
    return sa - sb;
  }
  return a.id < b.id ? -1 : a.id > b.id ? 1 : 0;
}

/** Applies `fn` to every message of every page of an infinite query's data. */
function mapPages(old: unknown, fn: (messages: unknown[], index: number) => unknown[]): unknown {
  if (!isObj(old) || !Array.isArray(old.pages)) {
    return old;
  }
  return {
    ...old,
    pages: old.pages.map((page: unknown, i: number) =>
      isObj(page) && Array.isArray(page.messages)
        ? { ...page, messages: fn(page.messages, i) }
        : page,
    ),
  };
}

function clearOlderChips(messages: unknown[], keepId: string): unknown[] {
  return messages.map((m) =>
    isMsg(m) && m.author === "chief_of_staff" && m.id !== keepId && hasChips(m)
      ? { ...m, quick_actions: [] }
      : m,
  );
}
const hasChips = (m: Msg) => Array.isArray(m.quick_actions) && m.quick_actions.length > 0;

function chatMessage(d: Obj): CacheEffect[] {
  if (!isStr(d.project) || !isMsg(d.message)) {
    return everything;
  }
  const message = d.message;
  return [
    {
      kind: "update",
      key: keys.chatMessages(d.project),
      update: (old) => {
        if (old === undefined) {
          return old;
        }
        if (!isObj(old) || !Array.isArray(old.pages)) {
          return SHAPE_MISMATCH;
        }
        const exists = old.pages.some(
          (p: unknown) =>
            isObj(p) &&
            Array.isArray(p.messages) &&
            p.messages.some((m) => isMsg(m) && m.id === message.id),
        );
        let next = mapPages(old, (messages, i) => {
          if (exists) {
            return messages.map((m) => (isMsg(m) && m.id === message.id ? message : m));
          }
          if (i !== 0) {
            return messages;
          }
          const at = messages.findIndex((m) => isMsg(m) && compare(message, m) < 0);
          const copy = [...messages];
          copy.splice(at < 0 ? copy.length : at, 0, message);
          return copy;
        });
        if (message.author === "chief_of_staff") {
          next = mapPages(next, (messages) => clearOlderChips(messages, message.id));
        }
        return next;
      },
    },
  ];
}

function quickActions(d: Obj): CacheEffect[] {
  if (!isStr(d.project) || !isStr(d.message_id) || !Array.isArray(d.quick_actions)) {
    return everything;
  }
  const { message_id: id, quick_actions: chips } = d as {
    message_id: string;
    quick_actions: unknown[];
  };
  return [
    {
      kind: "update",
      key: keys.chatMessages(d.project),
      update: (old) => {
        if (old === undefined) {
          return old;
        }
        if (!isObj(old) || !Array.isArray(old.pages)) {
          return SHAPE_MISMATCH;
        }
        let at: string | undefined;
        mapPages(old, (messages) => {
          for (const m of messages) {
            if (isMsg(m) && m.id === id) {
              at = m.at;
            }
          }
          return messages;
        });
        if (at === undefined) {
          return old;
        }
        const target = at;
        return mapPages(old, (messages) =>
          messages.map((m) => {
            if (!isMsg(m)) {
              return m;
            }
            if (m.id === id) {
              return { ...m, quick_actions: chips };
            }
            return m.author === "chief_of_staff" && hasChips(m) && m.at < target
              ? { ...m, quick_actions: [] }
              : m;
          }),
        );
      },
    },
  ];
}

/** The effects of one event on the cache (`previousEpoch`: the last `hello`'s). A known event with fields missing refetches everything. */
export function cacheEffects(
  event: FogondEvent,
  context: { previousEpoch?: string } = {},
): CacheEffect[] {
  const d = event.data;
  if (!isObj(d)) {
    return everything;
  }
  switch (event.type) {
    case "hello":
      // A new epoch is a new daemon run: its collector problems are gone.
      return isStr(d.epoch) &&
        context.previousEpoch !== undefined &&
        d.epoch !== context.previousEpoch
        ? [...everything, { kind: "collector", message: null }]
        : everything;
    case "resync":
      return everything;
    case "kitchen.changed":
      return [
        { kind: "set", key: keys.kitchenState(), data: d },
        inv(keys.projects()),
        inv(keys.syncPlan()),
        inv(["fogond", "chat"]),
      ];
    case "station.changed":
      return [
        inv(["fogond", "service"]),
        inv(keys.line()),
        inv(["fogond", "activity"]),
        inv(keys.brigade()),
        inv(["fogond", "brigade-agent"]),
      ];
    case "run.started":
    case "run.finished":
      return [
        inv(["fogond", "service"]),
        inv(keys.line()),
        inv(["fogond", "line-actions"]),
        inv(["fogond", "activity"]),
        inv(["fogond", "stats"]),
      ];
    case "station.action":
      return stationAction(d);
    case "issue.added":
    case "issue.status_changed":
    case "issue.sent_back":
    case "ticket.fired":
      return [inv(["fogond", "service"]), inv(["fogond", "activity"]), passKey(d)];
    case "pr.shipped":
      return [passKey(d), inv(["fogond", "service"]), inv(["fogond", "activity"])];
    case "pass.changed":
      return [passKey(d), inv(["fogond", "service"])];
    case "memory.decided":
      return [inv(["fogond", "pass"]), inv(keys.memoryProposals())];
    case "chat.message":
      return chatMessage(d);
    case "chat.cos_state":
      if (!isStr(d.project) || (d.cos_state !== "thinking" && d.cos_state !== "idle")) {
        return everything;
      }
      return [
        {
          kind: "update",
          key: keys.chat(d.project),
          update: (old) =>
            old === undefined
              ? old
              : isObj(old)
                ? { ...old, cos_state: d.cos_state }
                : SHAPE_MISMATCH,
        },
      ];
    case "chat.quick_actions":
      return quickActions(d);
    case "approval.created":
    case "approval.decided":
      return [inv(["fogond", "approvals"]), inv(["fogond", "chat-messages"])];
    case "collector.failed":
      return isStr(d.message) ? [{ kind: "collector", message: d.message }] : everything;
    case "collector.recovered":
      return [{ kind: "collector", message: null }];
    default:
      return everything;
  }
}
