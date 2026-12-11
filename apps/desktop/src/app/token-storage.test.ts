// @vitest-environment jsdom
import { createClient } from "@fogon/fogond-client";
import { afterEach, describe, expect, it, vi } from "vitest";

afterEach(() => vi.restoreAllMocks());

const TOKEN = "d".repeat(64);

describe("the token stays in memory (AC17)", () => {
  it("is never stored by a full session: connect, reads, a stream-like read and a POST", async () => {
    const setItem = vi.spyOn(Storage.prototype, "setItem");
    const cookie = vi.spyOn(document, "cookie", "set");
    const open = vi.fn();
    vi.stubGlobal("indexedDB", { open });
    const urls: string[] = [];
    const fetchFn = vi.fn(async (input: RequestInfo | URL) => {
      urls.push(String(input));
      return String(input).endsWith("/v1/health")
        ? Response.json({ contract_version: "2.0.0", setup_mode: false })
        : Response.json({ ok: true });
    }) as unknown as typeof fetch;
    const client = createClient({
      provider: async () => ({
        status: "ok",
        url: "http://127.0.0.1:4711",
        token: TOKEN,
        pid: 1,
        started_at: "2026-12-09T12:00:00Z",
      }),
      fetch: fetchFn,
    });
    await client.connect();
    await client.get("/v1/service");
    await client.post("/v1/things", { a: 1 });
    expect(setItem.mock.calls.flat().join(" ")).not.toContain(TOKEN);
    expect(cookie).not.toHaveBeenCalled();
    expect(open).not.toHaveBeenCalled();
    expect(urls.join(" ")).not.toContain(TOKEN);
    expect(JSON.stringify(client.state())).not.toContain(TOKEN);
  });
});
