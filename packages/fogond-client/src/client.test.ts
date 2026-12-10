import { describe, expect, it, vi } from "vitest";
import { type ConnectionResult, createClient, FogondError, isSupportedContract } from "./client.ts";
import { buildPath, isIssueKey, isName } from "./paths.ts";

const TOKEN = "a".repeat(64);
const OK: ConnectionResult = {
  status: "ok",
  url: "http://127.0.0.1:4711",
  token: TOKEN,
  pid: 1,
  started_at: "2026-12-09T12:00:00Z",
};

function health(version = "1.3.0", setup = false): Response {
  return Response.json({ contract_version: version, setup_mode: setup });
}

/** A fetch fake: `routes` answers by `METHOD path`; every call is recorded. */
function fakeFetch(routes: (method: string, url: string) => Response | Error | undefined) {
  const calls: { method: string; url: string; headers: Record<string, string>; body?: string }[] =
    [];
  const fn = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const method = init?.method ?? "GET";
    const url = String(input);
    calls.push({
      method,
      url,
      headers: init?.headers as Record<string, string>,
      body: init?.body as string | undefined,
    });
    const answer = routes(method, url) ?? Response.json({});
    if (answer instanceof Error) {
      throw answer;
    }
    return answer;
  });
  return { fn: fn as unknown as typeof fetch, calls };
}

describe("the client's requests (AC16)", () => {
  it("sends the bearer token, the JSON content type and an Idempotency-Key on a POST", async () => {
    const { fn, calls } = fakeFetch((_m, url) =>
      url.endsWith("/v1/health") ? health() : undefined,
    );
    const client = createClient({ provider: async () => OK, fetch: fn });
    await client.connect();
    await client.post("/v1/things", { a: 1 }, { idempotencyKey: "key-1" });
    const post = calls.at(-1);
    expect(post?.method).toBe("POST");
    expect(post?.headers.Authorization).toBe(`Bearer ${TOKEN}`);
    expect(post?.headers["Content-Type"]).toBe("application/json");
    expect(post?.headers["Idempotency-Key"]).toBe("key-1");
    expect(post?.body).toBe('{"a":1}');
  });

  it("generates a UUID idempotency key when the caller gives none", async () => {
    const { fn, calls } = fakeFetch((_m, url) =>
      url.endsWith("/v1/health") ? health() : undefined,
    );
    const client = createClient({ provider: async () => OK, fetch: fn });
    await client.post("/v1/things", {});
    expect(calls.at(-1)?.headers["Idempotency-Key"]).toMatch(/^[0-9a-f-]{36}$/);
  });

  it("answers a 401 by asking the provider again once and retrying once", async () => {
    const provider = vi.fn(async () => OK);
    let thingCalls = 0;
    const { fn, calls } = fakeFetch((_m, url) => {
      if (url.endsWith("/v1/health")) {
        return health();
      }
      thingCalls += 1;
      return thingCalls === 1 ? new Response("", { status: 401 }) : Response.json({ ok: true });
    });
    const client = createClient({ provider, fetch: fn });
    await client.connect();
    await expect(client.get("/v1/things")).resolves.toEqual({ ok: true });
    expect(provider).toHaveBeenCalledTimes(2);
    expect(calls.filter((c) => c.url.endsWith("/v1/things"))).toHaveLength(2);
  });

  it("gives up after a second 401 and shows the welcome state", async () => {
    const { fn } = fakeFetch((_m, url) =>
      url.endsWith("/v1/health") ? health() : new Response("", { status: 401 }),
    );
    const client = createClient({ provider: async () => OK, fetch: fn });
    await client.connect();
    await expect(client.get("/v1/things")).rejects.toMatchObject({
      code: "unauthorized",
      status: 401,
    });
    expect(client.state()).toEqual({ kind: "not_running", reason: "unauthorized" });
  });

  it("raises errors that carry the code and the status only", async () => {
    const { fn } = fakeFetch((_m, url) =>
      url.endsWith("/v1/health")
        ? health()
        : Response.json(
            { error: { code: "conflict", message: `leaks ${TOKEN}`, details: { token: TOKEN } } },
            { status: 409 },
          ),
    );
    const client = createClient({ provider: async () => OK, fetch: fn });
    const error = await client.get("/v1/things").catch((e: unknown) => e);
    expect(error).toBeInstanceOf(FogondError);
    expect(Object.keys(error as object).sort()).toEqual(["code", "status"]);
    expect(JSON.stringify(error)).not.toContain(TOKEN);
    expect(String((error as Error).message)).toBe("conflict");
    expect((error as FogondError).status).toBe(409);
  });

  it("keeps the daemon's one-line message and details apart from the enumerable fields (never serialized)", async () => {
    const { fn } = fakeFetch((_m, url) =>
      url.endsWith("/v1/health")
        ? health()
        : Response.json(
            { error: { code: "conflict", message: "the plan moved", details: { plan: { n: 1 } } } },
            { status: 409 },
          ),
    );
    const client = createClient({ provider: async () => OK, fetch: fn });
    const error = (await client.get("/v1/things").catch((e: unknown) => e)) as FogondError;
    expect(error.detail).toBe("the plan moved");
    expect(error.details).toEqual({ plan: { n: 1 } });
    expect(Object.keys(error).sort()).toEqual(["code", "status"]);
    expect(JSON.stringify(error)).not.toContain("the plan moved");
  });

  it("sends a DELETE with the bearer token and no body", async () => {
    const { fn, calls } = fakeFetch((_m, url) =>
      url.endsWith("/v1/health") ? health() : Response.json({ name: "x", sync_needed: true }),
    );
    const client = createClient({ provider: async () => OK, fetch: fn });
    await client.connect();
    await expect(client.delete("/v1/projects/x")).resolves.toEqual({
      name: "x",
      sync_needed: true,
    });
    const call = calls.at(-1);
    expect(call?.method).toBe("DELETE");
    expect(call?.headers.Authorization).toBe(`Bearer ${TOKEN}`);
    expect(call?.body).toBeUndefined();
  });

  it("gives an unknown error body a generic code", async () => {
    const { fn } = fakeFetch((_m, url) =>
      url.endsWith("/v1/health") ? health() : new Response("<html>", { status: 502 }),
    );
    const client = createClient({ provider: async () => OK, fetch: fn });
    await expect(client.get("/v1/things")).rejects.toMatchObject({ code: "http_502", status: 502 });
  });
});

describe("holding requests after a network failure (AC16b, N1)", () => {
  it("holds a read and a POST until the provider answers again, then sends them to the new URL", async () => {
    const NEW: ConnectionResult = { ...OK, url: "http://127.0.0.1:5000", token: "b".repeat(64) };
    let answer: ConnectionResult = OK;
    const provider = vi.fn(async () => answer);
    let down = false;
    const { fn, calls } = fakeFetch((_m, url) => {
      if (down && url.startsWith("http://127.0.0.1:4711")) {
        return new TypeError("fetch failed");
      }
      return url.endsWith("/v1/health") ? health() : undefined;
    });
    const client = createClient({ provider, fetch: fn });
    await client.connect();
    down = true;
    await expect(client.get("/v1/first")).rejects.toMatchObject({
      code: "network_error",
      status: 0,
    });
    const sentBefore = calls.length;
    answer = NEW;
    const read = client.get("/v1/read");
    const write = client.post("/v1/write", {});
    await Promise.all([read, write]);
    expect(provider).toHaveBeenCalledTimes(2); // once at start, once for the two held requests together
    const after = calls.slice(sentBefore);
    expect(after.some((c) => c.url.startsWith("http://127.0.0.1:4711"))).toBe(false);
    const held = after.filter((c) => c.url.endsWith("/v1/read") || c.url.endsWith("/v1/write"));
    expect(held).toHaveLength(2);
    for (const call of held) {
      expect(call.url.startsWith("http://127.0.0.1:5000")).toBe(true);
      expect(call.headers.Authorization).toBe(`Bearer ${"b".repeat(64)}`);
    }
  });

  it("fails both held requests with not_running and sends nothing when the provider refuses", async () => {
    let answer: ConnectionResult = OK;
    let down = false;
    const { fn, calls } = fakeFetch((_m, url) =>
      down ? new TypeError("fetch failed") : url.endsWith("/v1/health") ? health() : undefined,
    );
    const client = createClient({ provider: async () => answer, fetch: fn });
    await client.connect();
    down = true;
    await expect(client.get("/v1/first")).rejects.toMatchObject({ code: "network_error" });
    answer = { status: "not_running", reason: "stale_connection_file" };
    const sent = calls.length;
    const results = await Promise.allSettled([
      client.get("/v1/read"),
      client.post("/v1/write", {}),
    ]);
    for (const result of results) {
      expect(result).toMatchObject({ status: "rejected", reason: { code: "not_running" } });
    }
    expect(calls.length).toBe(sent);
    expect(client.state()).toEqual({ kind: "not_running", reason: "stale_connection_file" });
  });
});

describe("the health gate (AC18)", () => {
  it.each(["1.2.0", "1.9.0"])("connects to contract %s", async (version) => {
    const { fn } = fakeFetch(() => health(version));
    const client = createClient({ provider: async () => OK, fetch: fn });
    expect(await client.connect()).toEqual({ kind: "connected", setupMode: false });
  });

  it.each(["1.1.0", "2.0.0", "0.9.0", "garbage"])(
    "reports %s as incompatible and makes no other request",
    async (version) => {
      const { fn, calls } = fakeFetch(() => health(version));
      const client = createClient({ provider: async () => OK, fetch: fn });
      expect(await client.connect()).toEqual({ kind: "incompatible", contractVersion: version });
      await expect(client.get("/v1/service")).rejects.toMatchObject({ code: "incompatible" });
      expect(calls).toHaveLength(1);
    },
  );

  it("reports setup mode", async () => {
    const { fn } = fakeFetch(() => health("1.3.0", true));
    const client = createClient({ provider: async () => OK, fetch: fn });
    expect(await client.connect()).toEqual({ kind: "connected", setupMode: true });
  });

  it("reports the provider's reason when there is no daemon", async () => {
    const { fn, calls } = fakeFetch(() => health());
    const client = createClient({
      provider: async () => ({ status: "not_running", reason: "missing_file" }),
      fetch: fn,
    });
    expect(await client.connect()).toEqual({ kind: "not_running", reason: "missing_file" });
    expect(calls).toHaveLength(0);
  });

  it("is not running when the daemon does not answer", async () => {
    const { fn } = fakeFetch(() => new TypeError("refused"));
    const client = createClient({ provider: async () => OK, fetch: fn });
    expect(await client.connect()).toEqual({ kind: "not_running", reason: "unreachable" });
  });

  it("is not running when the provider throws", async () => {
    const client = createClient({
      provider: async () => {
        throw new Error("boom");
      },
      fetch: fakeFetch(() => health()).fn,
    });
    expect(await client.connect()).toEqual({ kind: "not_running", reason: "provider_failed" });
  });

  it("tells subscribers when the state changes", async () => {
    const client = createClient({ provider: async () => OK, fetch: fakeFetch(() => health()).fn });
    const listener = vi.fn();
    const unsubscribe = client.subscribe(listener);
    await client.connect();
    expect(listener).toHaveBeenCalled();
    unsubscribe();
    listener.mockClear();
    await client.connect();
    expect(listener).not.toHaveBeenCalled();
    expect(client.health()?.contract_version).toBe("1.3.0");
  });

  it("decides support from the version", () => {
    expect(isSupportedContract("1.2.0")).toBe(true);
    expect(isSupportedContract("1.10.3")).toBe(true);
    expect(isSupportedContract("1.1.9")).toBe(false);
  });
});

describe("the path builder (AC16c, N3)", () => {
  it("encodes every segment", () => {
    expect(buildPath(["issues", "a/b", "pass"])).toBe("/v1/issues/a%2Fb/pass");
    expect(buildPath(["x", "%2F"])).toBe("/v1/x/%252F");
    expect(buildPath(["x", "a b"])).toBe("/v1/x/a%20b");
    expect(buildPath(["x", "a?b#c"])).toBe("/v1/x/a%3Fb%23c");
  });

  it("refuses dot and empty segments", () => {
    for (const bad of ["..", ".", ""]) {
      expect(() => buildPath(["issues", bad])).toThrow("invalid_path");
    }
  });

  it("adds the defined query values", () => {
    expect(buildPath(["activity"], { agent: "dev", limit: 5, since: undefined })).toBe(
      "/v1/activity?agent=dev&limit=5",
    );
  });
});

describe("the route-parameter validators (AC48, AC42b)", () => {
  it.each(["FOGO-1", "A-1234567", "AB1-9"])("accepts the issue key %s", (key) => {
    expect(isIssueKey(key)).toBe(true);
  });
  it.each(["FOGO-1/x", "..", "fogo-1", "%2F", "FOGO-12345678", "1A-1", undefined])(
    "refuses the issue key %s",
    (key) => {
      expect(isIssueKey(key)).toBe(false);
    },
  );
  it.each(["dev", "a", "my-agent-2"])("accepts the name %s", (name) => {
    expect(isName(name)).toBe(true);
  });
  it.each(["a%2Fb", "..", "A", "x-", "-x", "a".repeat(64), undefined])(
    "refuses the name %s",
    (name) => {
      expect(isName(name)).toBe(false);
    },
  );
});
