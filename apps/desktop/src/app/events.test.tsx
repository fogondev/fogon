// @vitest-environment jsdom

import { createClient, type FogondEvent, keys } from "@fogon/fogond-client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Banners } from "./Banners.tsx";
import { FogondProvider } from "./connection.tsx";
import { EventStreamProvider, useFogondEvents } from "./events.tsx";

afterEach(cleanup);

const enc = new TextEncoder();

/** A fake daemon: health answers, and each `/v1/events` request gets a stream the test pushes into. */
function harness(path = "/service") {
  const streams: ReadableStreamDefaultController<Uint8Array>[] = [];
  let opens = 0;
  const fetchFake = vi.fn(async (input: RequestInfo | URL) => {
    if (String(input).endsWith("/v1/health")) {
      return Response.json({ contract_version: "2.0.0", setup_mode: false });
    }
    opens += 1;
    return new Response(
      new ReadableStream<Uint8Array>({
        start(controller) {
          streams.push(controller);
        },
      }),
      { status: 200 },
    );
  });
  const client = createClient({
    provider: async () => ({
      status: "ok",
      url: "http://127.0.0.1:4711",
      token: "t".repeat(64),
      pid: 1,
      started_at: "x",
    }),
    fetch: fetchFake as unknown as typeof fetch,
  });
  const queryClient = new QueryClient({
    defaultOptions: { queries: { staleTime: Number.POSITIVE_INFINITY } },
  });
  let n = 0;
  const push = async (type: string, data: unknown) => {
    await waitFor(() => expect(streams.length).toBeGreaterThan(0));
    n += 1;
    await act(async () => {
      streams
        .at(-1)
        ?.enqueue(
          enc.encode(`id: a1b2c3d4-${n}\nevent: ${type}\ndata: ${JSON.stringify(data)}\n\n`),
        );
      await new Promise((r) => setTimeout(r, 5));
    });
  };
  const wrap = (children: React.ReactNode) =>
    render(
      <MemoryRouter initialEntries={[path]}>
        <FogondProvider client={client}>
          <QueryClientProvider client={queryClient}>
            <EventStreamProvider>{children}</EventStreamProvider>
          </QueryClientProvider>
        </FogondProvider>
      </MemoryRouter>,
    );
  return {
    client,
    queryClient,
    streams,
    push,
    wrap,
    opens: () => opens,
    closeStream: () => streams.at(-1)?.close(),
  };
}

function Listener({ on }: { on: (event: FogondEvent) => void }) {
  useFogondEvents(on);
  return null;
}

const issue = (key: string) => ({ issue: { key, title: null } });

describe("EventStreamProvider (AC23b)", () => {
  it("invalidates only the matching queries", async () => {
    const h = harness();
    h.queryClient.setQueryData(keys.pass("FOGO-1"), 1);
    h.queryClient.setQueryData(keys.pass("FOGO-2"), 2);
    h.wrap(null);
    await h.push("pass.changed", issue("FOGO-1"));
    expect(h.queryClient.getQueryState(keys.pass("FOGO-1"))?.isInvalidated).toBe(true);
    expect(h.queryClient.getQueryState(keys.pass("FOGO-2"))?.isInvalidated).toBe(false);
  });

  it("sets and updates cached data", async () => {
    const h = harness();
    h.queryClient.setQueryData(keys.chat("fogon"), {
      project: "fogon",
      chats: [{ id: "c1", agent_state: "idle" }],
    });
    h.wrap(null);
    await h.push("kitchen.changed", { open: true });
    await h.push("chat.agent_state", { project: "fogon", chat: "c1", agent_state: "thinking" });
    expect(h.queryClient.getQueryData(keys.kitchenState())).toEqual({ open: true });
    expect(h.queryClient.getQueryData(keys.chat("fogon"))).toEqual({
      project: "fogon",
      chats: [{ id: "c1", agent_state: "thinking" }],
    });
  });

  it("invalidates the key when cached data has an unexpected shape", async () => {
    const h = harness();
    h.queryClient.setQueryData(keys.chat("fogon"), 5);
    h.wrap(null);
    await h.push("chat.agent_state", { project: "fogon", chat: "c1", agent_state: "idle" });
    expect(h.queryClient.getQueryData(keys.chat("fogon"))).toBe(5);
    expect(h.queryClient.getQueryState(keys.chat("fogon"))?.isInvalidated).toBe(true);
  });

  it("tells listeners after the effects, and a throwing listener does not stop the next event", async () => {
    const h = harness();
    const seen: unknown[] = [];
    h.wrap(
      <Listener
        on={(event) => {
          seen.push([event.type, h.queryClient.getQueryData(keys.kitchenState())]);
          throw new Error("listener failed");
        }}
      />,
    );
    await h.push("kitchen.changed", { open: true });
    await h.push("kitchen.changed", { open: false });
    expect(seen).toEqual([
      ["kitchen.changed", { open: true }],
      ["kitchen.changed", { open: false }],
    ]);
  });

  it("opens one stream", async () => {
    const h = harness();
    h.wrap(null);
    await h.push("hello", { epoch: "e" });
    expect(h.opens()).toBe(1);
  });
});

describe("the banners (AC23c)", () => {
  it("shows Reconnecting… after a drop and hides it after the next frame", async () => {
    const h = harness();
    h.wrap(<Banners />);
    await h.push("hello", { epoch: "e" });
    expect(screen.queryByText("Reconnecting…")).toBeNull();
    await act(async () => {
      h.closeStream();
      await new Promise((r) => setTimeout(r, 20));
    });
    expect(screen.getByText("Reconnecting…").closest("[role=status]")).toBeTruthy();
    // the second attempt waits 0.5 s, then opens a new stream
    await waitFor(() => expect(h.streams.length).toBe(2), { timeout: 2000 });
    await h.push("hello", { epoch: "e" });
    await waitFor(() => expect(screen.queryByText("Reconnecting…")).toBeNull());
  });

  it("shows a collector failure as cut text, and clears it on recovery", async () => {
    const h = harness();
    const { container } = h.wrap(<Banners />);
    await h.push("collector.failed", { message: `<img src=x onerror=alert(1)>${"y".repeat(400)}` });
    expect(container.querySelector("img")).toBeNull();
    const banner = screen
      .getByText(/The kitchen lost touch with the orchestrator:/)
      .closest("[role=status]");
    expect(banner).toBeTruthy();
    const shown = banner?.textContent ?? "";
    expect(shown).toContain("<img src=x onerror=alert(1)>");
    expect(shown.endsWith("…")).toBe(true);
    expect(shown.length).toBeLessThan(400);
    await h.push("collector.recovered", {});
    expect(screen.queryByText(/lost touch/)).toBeNull();
  });

  it("hides Reconnecting… on the welcome screen", async () => {
    const h = harness("/welcome");
    h.wrap(<Banners />);
    await h.push("hello", { epoch: "e" });
    await act(async () => {
      h.closeStream();
      await new Promise((r) => setTimeout(r, 20));
    });
    expect(screen.queryByText("Reconnecting…")).toBeNull();
  });
});
