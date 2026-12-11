// @vitest-environment jsdom

import { createClient } from "@fogon/fogond-client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { createMemoryRouter, RouterProvider } from "react-router";
import { afterEach, describe, expect, it, vi } from "vitest";
import { FogondProvider } from "../../app/connection.tsx";
import { EventStreamProvider } from "../../app/events.tsx";
import { appRoutes } from "../../app/routes.tsx";

vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: vi.fn() }));

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const enc = new TextEncoder();
type Obj = Record<string, unknown>;

const error = (status: number, code: string) =>
  Response.json({ error: { code, message: "x" } }, { status });

const STATION: Obj = {
  name: "developer",
  display_name: "Dev",
  role: "developer",
  provider: "claude",
  runtime: "host",
  tagline: "Writes the code",
};

const DETAIL: Obj = {
  ...STATION,
  personality: { autonomy: "high", verbosity: "low", strictness: null },
  memory: [
    {
      ref: "m1",
      tier: "semantic",
      title: "Use [a link](javascript:alert(1))",
      body: "See https://example.com/x and ![i](https://evil.example/p.png)",
      agent: "developer",
      task: "FOGO-3",
      date: "2026-12-08T09:00:00Z",
    },
  ],
  memory_status: "available",
  recipe: "# Developer\nDo the work.",
  permissions: [
    { rule: "write: src/**", source: "role" },
    { rule: "command: cargo", source: "stack_commands" },
  ],
  skills: [],
  subagents: [],
  provider_config: { permissions: { allow: ["Read"] } },
};

interface Setup {
  list?: () => Response;
  detail?: (agent: string) => Response;
}

function mount(path: string, setup: Setup = {}) {
  const calls: string[] = [];
  const streams: ReadableStreamDefaultController<Uint8Array>[] = [];
  const fetchFn = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(String(input));
    calls.push(`${init?.method ?? "GET"} ${url.pathname}`);
    if (url.pathname === "/v1/health") {
      return Response.json({ contract_version: "1.4.0", setup_mode: false });
    }
    if (url.pathname === "/v1/events") {
      return new Response(
        new ReadableStream<Uint8Array>({
          start(controller) {
            streams.push(controller);
          },
        }),
        { status: 200 },
      );
    }
    if (url.pathname === "/v1/brigade") {
      return (
        setup.list?.() ??
        Response.json({
          stations: [
            STATION,
            { ...STATION, name: "qa", role: "qa", display_name: null, tagline: null },
          ],
        })
      );
    }
    const agent = /^\/v1\/brigade\/(.+)$/.exec(url.pathname)?.[1];
    if (agent !== undefined) {
      return setup.detail?.(agent) ?? Response.json(DETAIL);
    }
    return error(404, "not_found");
  });
  const client = createClient({
    provider: async () => ({
      status: "ok",
      url: "http://127.0.0.1:4711",
      token: "t".repeat(64),
      pid: 1,
      started_at: "x",
    }),
    fetch: fetchFn as unknown as typeof fetch,
  });
  const router = createMemoryRouter(appRoutes({ gallery: false }), { initialEntries: [path] });
  render(
    <FogondProvider client={client}>
      <QueryClientProvider
        client={
          new QueryClient({ defaultOptions: { queries: { staleTime: Infinity, retry: false } } })
        }
      >
        <EventStreamProvider>
          <RouterProvider router={router} />
        </EventStreamProvider>
      </QueryClientProvider>
    </FogondProvider>,
  );
  const push = async (type: string, data: unknown) => {
    await waitFor(() => expect(streams.length).toBeGreaterThan(0));
    await act(async () => {
      streams
        .at(-1)
        ?.enqueue(enc.encode(`id: a1b2c3d4-1\nevent: ${type}\ndata: ${JSON.stringify(data)}\n\n`));
      await new Promise((r) => setTimeout(r, 5));
    });
  };
  return { calls, push, router };
}

describe("Brigade list", () => {
  it("shows every station with role, provider, runtime and tagline, each linking to its detail", async () => {
    mount("/brigade");
    const list = await screen.findByRole("list", { name: "Stations" });
    const rows = within(list).getAllByRole("listitem");
    expect(rows).toHaveLength(2);
    const dev = rows[0] as HTMLElement;
    expect(within(dev).getByText("Dev")).toBeTruthy();
    // The role reads as words, and only when the station's name does not already say it.
    expect(within(dev).getByText("Developer")).toBeTruthy();
    expect(within(dev).getByText("claude")).toBeTruthy();
    expect(within(dev).getByText("host")).toBeTruthy();
    expect(within(dev).getByText("Writes the code")).toBeTruthy();
    expect(within(dev).getByRole("link").getAttribute("href")).toBe("/brigade/developer");
    // A station without display name or tagline falls back to its name, in words, without repeating its role.
    const qa = rows[1] as HTMLElement;
    expect(within(qa).getByText("QA")).toBeTruthy();
    expect(within(qa).queryByText("qa")).toBeNull();
  });

  it("names the provider and the runtime of each row for a screen reader", async () => {
    mount("/brigade");
    const list = await screen.findByRole("list", { name: "Stations" });
    const link = within(list).getAllByRole("link")[0] as HTMLElement;
    expect(link.textContent).toContain("Provider claude");
    expect(link.textContent).toContain("Runtime host");
  });

  it("has no edit controls", async () => {
    mount("/brigade");
    await screen.findByRole("list", { name: "Stations" });
    // The screen itself (the sidebar has the project actions).
    const screenMain = within(screen.getByRole("main"));
    expect(screenMain.queryAllByRole("button")).toHaveLength(0);
    expect(screenMain.queryAllByRole("textbox")).toHaveLength(0);
  });

  it("refetches when a station changes", async () => {
    let n = 0;
    const m = mount("/brigade", {
      list: () =>
        Response.json({
          stations: [{ ...STATION, tagline: n++ === 0 ? "first tagline" : "second tagline" }],
        }),
    });
    await screen.findByText("first tagline");
    await m.push("station.changed", { agent: "developer" });
    await screen.findByText("second tagline");
  });

  it("explains a failure and retries", async () => {
    let fail = true;
    mount("/brigade", {
      list: () =>
        fail ? error(502, "orchestrator_unavailable") : Response.json({ stations: [STATION] }),
    });
    expect(await screen.findByText("Multica did not answer")).toBeTruthy();
    fail = false;
    await userEvent.click(screen.getByRole("button", { name: "Try again" }));
    expect(await screen.findByText("Writes the code")).toBeTruthy();
  });

  it("shows an empty state with no stations", async () => {
    mount("/brigade", { list: () => Response.json({ stations: [] }) });
    expect(await screen.findByText("No stations yet")).toBeTruthy();
  });
});

describe("Brigade detail", () => {
  it("shows the setup, the personality (strictness by default) and the memory, in words", async () => {
    mount("/brigade/developer");
    expect(await screen.findByText("Writes the code")).toBeTruthy();
    expect(screen.getByRole("heading", { level: 1, name: "Dev" })).toBeTruthy();
    const setup = screen.getByRole("region", { name: "Setup" });
    expect(within(setup).getByText("Developer")).toBeTruthy();
    expect(within(setup).getByText("claude")).toBeTruthy();
    expect(within(setup).getByText("host")).toBeTruthy();
    const personality = screen.getByRole("region", { name: "Personality" });
    expect(within(personality).getByText("High")).toBeTruthy();
    expect(within(personality).getByText("Low")).toBeTruthy();
    expect(within(personality).getByText("Default")).toBeTruthy();
    // Each knob says what it does.
    expect(within(personality).getByText(/before asking the Chief of Staff/)).toBeTruthy();
    const memory = screen.getByRole("region", { name: "Memory" });
    expect(within(memory).getByText("Semantic")).toBeTruthy();
  });

  it("leaves out the role when it only repeats the station's name", async () => {
    mount("/brigade/developer", {
      detail: () => Response.json({ ...DETAIL, display_name: null }),
    });
    const setup = await screen.findByRole("region", { name: "Setup" });
    expect(screen.getByRole("heading", { level: 1, name: "Developer" })).toBeTruthy();
    expect(within(setup).queryByText("Role")).toBeNull();
    expect(within(setup).getByText("Provider")).toBeTruthy();
  });

  it("goes back to the brigade from its breadcrumb", async () => {
    const m = mount("/brigade/developer");
    await screen.findByText("Writes the code");
    const trail = screen.getByRole("navigation", { name: "Breadcrumb" });
    await userEvent.click(within(trail).getByRole("link", { name: "Brigade" }));
    await waitFor(() => expect(m.router.state.location.pathname).toBe("/brigade"));
  });

  it("keeps Advanced closed until it is opened, and closes it again", async () => {
    const user = userEvent.setup();
    mount("/brigade/developer");
    await screen.findByText("Writes the code");
    const advanced = screen.getByRole("button", { name: /^Advanced/ });
    expect(advanced.getAttribute("aria-expanded")).toBe("false");
    expect(screen.queryByText("Do the work.", { exact: false })).toBeNull();

    await user.click(advanced);
    expect(advanced.getAttribute("aria-expanded")).toBe("true");
    const main = within(screen.getByRole("main"));
    expect(main.getByText("Do the work.", { exact: false })).toBeTruthy();
    expect(main.getByText("write: src/**")).toBeTruthy();
    expect(main.getByText("Stack commands")).toBeTruthy();
    expect(main.getByText(/"allow"/)).toBeTruthy();
    expect(main.getAllByText("None").length).toBe(2);

    await user.click(advanced);
    expect(advanced.getAttribute("aria-expanded")).toBe("false");
    await waitFor(() => expect(screen.queryByText("Do the work.", { exact: false })).toBeNull());
  });

  it("is read-only: no buttons but Advanced, no fields or switches, and only GET requests", async () => {
    const m = mount("/brigade/developer");
    await screen.findByText("Writes the code");
    const main = within(screen.getByRole("main"));
    expect(main.getAllByRole("button").map((b) => b.getAttribute("aria-expanded"))).toEqual([
      "false",
    ]);
    for (const role of ["textbox", "switch", "checkbox", "combobox"]) {
      expect(main.queryAllByRole(role), role).toHaveLength(0);
    }
    expect(m.calls.filter((c) => !c.startsWith("GET"))).toEqual([]);
  });

  it("renders memory and agent text inert", async () => {
    mount("/brigade/developer");
    const memory = await screen.findByRole("region", { name: "Memory" });
    expect(memory.querySelector("img")).toBeNull();
    expect(within(memory).queryByRole("link", { name: /a link/ })).toBeNull();
    expect(memory.textContent).toContain("[a link](javascript:alert(1))");
  });

  it("cuts a recipe and a provider config over 64 KiB and says so", async () => {
    mount("/brigade/developer", {
      detail: () =>
        Response.json({
          ...DETAIL,
          recipe: "a".repeat(70_000),
          provider_config: { big: "b".repeat(70_000) },
        }),
    });
    await userEvent.click(await screen.findByRole("button", { name: /^Advanced/ }));
    expect(screen.getAllByText("Truncated at 64 KiB")).toHaveLength(2);
    const recipe = within(screen.getByRole("region", { name: "Recipe" })).getByText(/^a+$/);
    expect(recipe.textContent?.length).toBe(65_536);
  });

  it("says when memory is not available", async () => {
    mount("/brigade/developer", {
      detail: () => Response.json({ ...DETAIL, memory: [], memory_status: "missing" }),
    });
    expect(await screen.findByText("No memory database yet")).toBeTruthy();
  });

  it("explains not_found and a refused detail", async () => {
    mount("/brigade/ghost", { detail: () => error(404, "not_found") });
    expect(await screen.findByText("The brigade has no such station")).toBeTruthy();
    cleanup();
    mount("/brigade/developer", { detail: () => error(409, "refused") });
    expect(await screen.findByText("This station cannot be shown")).toBeTruthy();
  });

  it("makes no request for an invalid agent route", async () => {
    const m = mount("/brigade/A");
    expect(await screen.findByTestId("not-found")).toBeTruthy();
    expect(m.calls.filter((c) => c.includes("/v1/brigade"))).toEqual([]);
  });
});
