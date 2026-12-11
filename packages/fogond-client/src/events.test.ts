import { describe, expect, it, vi } from "vitest";
import { type ConnectionResult, createClient, FogondError } from "./client.ts";
import { type FogondEvent, type StreamStatus, startEventStream } from "./events.ts";
import { MAX_EVENT_BYTES } from "./sse.ts";

const TOKEN = "t".repeat(64);
const URL_BASE = "http://127.0.0.1:4711";
const OK: ConnectionResult = { status: "ok", url: URL_BASE, token: TOKEN, pid: 1, started_at: "x" };
const enc = new TextEncoder();

type Script = (signal: AbortSignal | undefined) => Response | Promise<Response> | Error;

function stream(chunks: (string | Uint8Array)[], end: "close" | "error" | "hang" = "close") {
  return new Response(
    new ReadableStream<Uint8Array>({
      start(c) {
        for (const chunk of chunks) {
          c.enqueue(typeof chunk === "string" ? enc.encode(chunk) : chunk);
        }
        if (end === "close") {
          c.close();
        } else if (end === "error") {
          c.error(new Error("boom"));
        }
      },
    }),
    { status: 200 },
  );
}

function hello(id: string, extra = ""): string {
  return `id: ${id}\nevent: hello\ndata: {"epoch":"e"}\n\n${extra}`;
}

function setup(scripts: Script[], provider?: () => Promise<ConnectionResult>) {
  const calls: { url: string; headers: Record<string, string> }[] = [];
  const order: string[] = [];
  let next = 0;
  const fn = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input);
    calls.push({ url, headers: init?.headers as Record<string, string> });
    if (url.endsWith("/v1/health")) {
      return Response.json({ contract_version: "2.0.0", setup_mode: false });
    }
    order.push("request");
    const script = scripts[next++];
    if (script === undefined) {
      return new Promise<Response>((_res, rej) => {
        init?.signal?.addEventListener("abort", () => rej(new DOMException("a", "AbortError")));
      });
    }
    const answer = script(init?.signal ?? undefined);
    if (answer instanceof Error) {
      throw answer;
    }
    return answer;
  });
  const providerCalls = vi.fn(provider ?? (async () => OK));
  const client = createClient({
    provider: async () => {
      order.push("provider");
      return providerCalls();
    },
    fetch: fn as unknown as typeof fetch,
  });
  const events: FogondEvent[] = [];
  const statuses: StreamStatus[] = [];
  const waits: number[] = [];
  const start = () =>
    startEventStream({
      client,
      onEvent: (e) => events.push(e),
      onStatus: (s) => statuses.push(s),
      sleep: async (ms) => {
        waits.push(ms);
        await new Promise((r) => setTimeout(r, 1));
      },
    });
  const eventCalls = () => calls.filter((c) => c.url.endsWith("/v1/events"));
  return { client, calls, eventCalls, order, events, statuses, waits, start, providerCalls };
}

const ok =
  (...chunks: string[]) =>
  () =>
    stream(chunks);
const status = (code: number, error: string) => () =>
  Response.json({ error: { code: error } }, { status: code });

describe("the reconnect policy (AC22)", () => {
  it("waits 0.5, 1, 2, 4, 8, 10, 10 s after successive drops and resets on a first frame", async () => {
    const drops: Script[] = Array.from({ length: 7 }, () => () => stream([]));
    const h = setup([...drops, ok(hello("a1b2c3d4-1"))]);
    const s = h.start();
    await vi.waitFor(() => expect(h.waits.length).toBeGreaterThanOrEqual(8));
    s.stop();
    expect(h.waits.slice(0, 8)).toEqual([500, 1000, 2000, 4000, 8000, 10000, 10000, 500]);
  });

  it("waits 10 s after a 503 without calling the provider again", async () => {
    const h = setup([status(503, "too_many_streams")]);
    const s = h.start();
    await vi.waitFor(() => expect(h.waits).toEqual([10000]));
    s.stop();
    expect(h.providerCalls).toHaveBeenCalledTimes(1);
    expect(h.statuses).toEqual(["reconnecting"]);
  });

  it("treats a keep-alive comment as a first frame", async () => {
    const h = setup([ok(": hi\n\n"), () => stream([])]);
    const s = h.start();
    await vi.waitFor(() => expect(h.waits.length).toBeGreaterThanOrEqual(2));
    s.stop();
    expect(h.statuses.slice(0, 2)).toEqual(["open", "reconnecting"]);
    expect(h.waits.slice(0, 2)).toEqual([500, 1000]);
  });
});

describe("resume (AC22b)", () => {
  it("sends Last-Event-ID as a header only, and never puts anything in the URL", async () => {
    const h = setup([ok(hello("a1b2c3d4-5")), ok(hello("a1b2c3d4-6"))]);
    const s = h.start();
    await vi.waitFor(() => expect(h.eventCalls().length).toBeGreaterThanOrEqual(3));
    s.stop();
    const [first, second, third] = h.eventCalls();
    expect(first?.headers["Last-Event-ID"]).toBeUndefined();
    expect(second?.headers["Last-Event-ID"]).toBe("a1b2c3d4-5");
    expect(third?.headers["Last-Event-ID"]).toBe("a1b2c3d4-6");
    for (const call of h.eventCalls()) {
      expect(call.url).toBe(`${URL_BASE}/v1/events`);
    }
  });
});

describe("the filter (AC21c)", () => {
  it("ignores unknown types, bad JSON and bad ids, and keeps the resume point", async () => {
    const h = setup([
      ok(
        "id: a1b2c3d4-1\nevent: hello\ndata: {}\n\n",
        "id: a1b2c3d4-2\nevent: future.thing\ndata: {}\n\n",
        "id: a1b2c3d4-3\nevent: resync\ndata: {not json\n\n",
        "id: BAD\nevent: resync\ndata: {}\n\n",
      ),
      ok("id: a1b2c3d4-9\nevent: resync\ndata: {}\n\n"),
    ]);
    const s = h.start();
    await vi.waitFor(() => expect(h.events.length).toBe(2));
    s.stop();
    expect(h.events.map((e) => e.id)).toEqual(["a1b2c3d4-1", "a1b2c3d4-9"]);
    expect(h.eventCalls()[1]?.headers["Last-Event-ID"]).toBe("a1b2c3d4-1");
  });

  it("does not stop when the consumer throws", async () => {
    const h = setup([ok(hello("a1b2c3d4-1", hello("a1b2c3d4-2")))]);
    const seen: string[] = [];
    const s = startEventStream({
      client: h.client,
      onEvent: (e) => {
        seen.push(e.id);
        throw new Error("x");
      },
      onStatus: () => undefined,
      sleep: async () => undefined,
    });
    await vi.waitFor(() => expect(seen).toEqual(["a1b2c3d4-1", "a1b2c3d4-2"]));
    s.stop();
  });
});

describe("N1 after a drop (AC21b, AC22c)", () => {
  const dropScripts: [string, Script][] = [
    ["ends", () => stream([hello("a1b2c3d4-1")])],
    ["fails while reading", () => stream([hello("a1b2c3d4-1")], "error")],
    ["exceeds the cap", () => stream([`data: ${"x".repeat(MAX_EVENT_BYTES + 1)}`])],
  ];
  it.each(dropScripts)(
    "an open stream that %s asks the provider before any request",
    async (_n, script) => {
      const h = setup([script]);
      const s = h.start();
      await vi.waitFor(() => expect(h.eventCalls().length).toBe(2));
      s.stop();
      const afterFirst = h.order.indexOf("request");
      expect(h.order.slice(afterFirst + 1, afterFirst + 3)).toEqual(["provider", "request"]);
    },
  );

  it("holds a get and a post after a drop until the provider answers, and sends nothing when it says not_running", async () => {
    let allow = false;
    const h = setup([ok(hello("a1b2c3d4-1"))], async () =>
      allow ? OK : ({ status: "not_running", reason: "down" } as ConnectionResult),
    );
    allow = true;
    await h.client.connect();
    allow = false;
    const s = h.start();
    await vi.waitFor(() => expect(h.waits.length).toBeGreaterThan(0));
    const before = h.calls.length;
    await expect(h.client.get("/v1/kitchen")).rejects.toMatchObject({ code: "not_running" });
    await expect(h.client.post("/v1/x", {})).rejects.toMatchObject({ code: "not_running" });
    s.stop();
    expect(h.calls.slice(before).filter((c) => !c.url.endsWith("/v1/health"))).toEqual([]);
  });

  it("stop() sends nothing afterwards and does not report a drop", async () => {
    const h = setup([]);
    const s = h.start();
    await vi.waitFor(() => expect(h.eventCalls().length).toBe(1));
    s.stop();
    await new Promise((r) => setTimeout(r, 10));
    expect(h.eventCalls().length).toBe(1);
    expect(h.providerCalls).toHaveBeenCalledTimes(1);
    expect(h.statuses).toEqual([]);
    expect(h.client.state().kind).toBe("connected");
  });
});

describe("openEvents (AC22d)", () => {
  const controller = () => new AbortController();

  it("sends Accept and Authorization", async () => {
    const h = setup([ok()]);
    await h.client.openEvents({ signal: controller().signal });
    const call = h.eventCalls()[0];
    expect(call?.headers.Accept).toBe("text/event-stream");
    expect(call?.headers.Authorization).toBe(`Bearer ${TOKEN}`);
  });

  it("leaves out a malformed Last-Event-ID", async () => {
    const h = setup([ok()]);
    await h.client.openEvents({ lastEventId: "../x", signal: controller().signal });
    expect(h.eventCalls()[0]?.headers["Last-Event-ID"]).toBeUndefined();
  });

  it("retries once after a 401 and rejects after a second", async () => {
    const h = setup([() => new Response(null, { status: 401 }), ok()]);
    await h.client.openEvents({ signal: controller().signal });
    expect(h.providerCalls).toHaveBeenCalledTimes(2);

    const g = setup([
      () => new Response(null, { status: 401 }),
      () => new Response(null, { status: 401 }),
    ]);
    const error = await g.client
      .openEvents({ signal: controller().signal })
      .catch((e: unknown) => e);
    expect(error).toBeInstanceOf(FogondError);
    expect(error).toMatchObject({ code: "unauthorized", status: 401 });
    expect(JSON.stringify(error)).not.toContain(TOKEN);
    expect((error as Error).message).not.toContain(TOKEN);
  });

  it("maps errors to code and status, a network failure to network_error and an abort to aborted", async () => {
    const h = setup([status(503, "too_many_streams"), () => new Error("net")]);
    await expect(h.client.openEvents({ signal: controller().signal })).rejects.toMatchObject({
      code: "too_many_streams",
      status: 503,
    });
    await expect(h.client.openEvents({ signal: controller().signal })).rejects.toMatchObject({
      code: "network_error",
    });
    const c = controller();
    const g = setup([]);
    const pending = g.client.openEvents({ signal: c.signal });
    await vi.waitFor(() => expect(g.eventCalls().length).toBe(1));
    c.abort();
    await expect(pending).rejects.toMatchObject({ code: "aborted", status: 0 });
    expect(g.client.state().kind).toBe("connected");
  });
});
