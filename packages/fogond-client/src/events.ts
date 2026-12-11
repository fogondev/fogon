/** The stream loop over `GET /v1/events` (FOGO-157): resume, backoff, `503`, and the N1 recheck after every drop. */
import { type FogondClient, FogondError } from "./client.ts";
import type { FogondEvent, KnownEventType } from "./rules.ts";
import { createSseParser } from "./sse.ts";

export type { FogondEvent, KnownEventType } from "./rules.ts";

/** The loop's state, for the "Reconnecting…" banner. */
export type StreamStatus = "idle" | "open" | "reconnecting";

const KNOWN_TYPES = [
  "hello",
  "resync",
  "issue.added",
  "issue.status_changed",
  "run.started",
  "run.finished",
  "station.changed",
  "kitchen.changed",
  "pr.shipped",
  "pass.changed",
  "ticket.fired",
  "chat.message",
  "chat.agent_state",
  "chat.quick_actions",
  "chat.perspective",
  "approval.created",
  "approval.decided",
  "problem.created",
  "problem.repeated",
  "problem.resolved",
  "collector.failed",
  "collector.recovered",
] as const satisfies readonly KnownEventType[];

// Compile-time check: every type of the contract is in the list.
type Missing = Exclude<KnownEventType, (typeof KNOWN_TYPES)[number]>;
const allKnown: [Missing] extends [never] ? true : never = true;
void allKnown;

const KNOWN = new Set<string>(KNOWN_TYPES);
const EVENT_ID = /^[0-9a-f]{8}-[0-9]{1,19}$/;
/** Waits after successive drops: 0.5 s doubling to 8 s, then 10 s. */
export const BACKOFF_MS = [500, 1000, 2000, 4000, 8000, 10_000] as const;
/** The wait after `503 too_many_streams`. */
export const TOO_MANY_STREAMS_MS = 10_000;

function defaultSleep(ms: number, signal: AbortSignal): Promise<void> {
  return new Promise((resolve) => {
    if (signal.aborted) {
      resolve();
      return;
    }
    const timer = setTimeout(done, ms);
    function done() {
      clearTimeout(timer);
      signal.removeEventListener("abort", done);
      resolve();
    }
    signal.addEventListener("abort", done);
  });
}

/** Starts the one stream of a window. `stop()` aborts it without counting as a drop. */
export function startEventStream(options: {
  client: FogondClient;
  onEvent: (event: FogondEvent) => void;
  onStatus: (status: StreamStatus) => void;
  /** Test seam. */
  sleep?: (ms: number, signal: AbortSignal) => Promise<void>;
}): { stop(): void } {
  const { client, onEvent, onStatus, sleep = defaultSleep } = options;
  const controller = new AbortController();
  const { signal } = controller;
  let status: StreamStatus = "idle";
  let lastEventId: string | undefined;
  let attempt = 0;

  function setStatus(next: StreamStatus): void {
    if (status !== next) {
      status = next;
      onStatus(next);
    }
  }

  function firstFrame(): void {
    attempt = 0;
    setStatus("open");
  }

  function deliver(raw: { id: string | undefined; type: string; data: string }): void {
    firstFrame();
    if (!KNOWN.has(raw.type) || raw.id === undefined || !EVENT_ID.test(raw.id)) {
      return;
    }
    let data: unknown;
    try {
      data = JSON.parse(raw.data);
    } catch {
      return;
    }
    lastEventId = raw.id;
    try {
      onEvent({ id: raw.id, type: raw.type as KnownEventType, data });
    } catch {
      // A failing consumer never stops the stream.
    }
  }

  async function read(response: Response): Promise<void> {
    const reader = response.body?.getReader();
    if (reader === undefined) {
      return;
    }
    const parser = createSseParser(deliver, firstFrame);
    try {
      for (;;) {
        const { done, value } = await reader.read();
        if (done) {
          return;
        }
        parser.push(value);
      }
    } finally {
      await reader.cancel().catch(() => undefined);
    }
  }

  function untilConnected(): Promise<void> {
    return new Promise((resolve) => {
      if (client.state().kind === "connected" || signal.aborted) {
        resolve();
        return;
      }
      const stopWaiting = () => {
        unsubscribe();
        signal.removeEventListener("abort", stopWaiting);
        resolve();
      };
      const unsubscribe = client.subscribe(() => {
        if (client.state().kind === "connected") {
          stopWaiting();
        }
      });
      signal.addEventListener("abort", stopWaiting);
    });
  }

  function backoff(): number {
    const ms = BACKOFF_MS[Math.min(attempt, BACKOFF_MS.length - 1)] ?? 10_000;
    attempt += 1;
    return ms;
  }

  async function loop(): Promise<void> {
    while (!signal.aborted) {
      let waitMs: number | undefined;
      try {
        const response = await client.openEvents({ lastEventId, signal });
        try {
          await read(response);
        } catch {
          // fall through: a failed read is a drop
        }
        if (signal.aborted) {
          return;
        }
        client.streamDropped();
        setStatus("reconnecting");
        waitMs = backoff();
      } catch (error) {
        if (signal.aborted) {
          return;
        }
        setStatus("reconnecting");
        if (error instanceof FogondError && error.code === "too_many_streams") {
          waitMs = TOO_MANY_STREAMS_MS;
        } else if (error instanceof FogondError && error.code === "incompatible") {
          await untilConnected();
          continue;
        } else {
          waitMs = backoff();
        }
      }
      await sleep(waitMs, signal);
    }
  }

  void loop();
  return { stop: () => controller.abort() };
}
