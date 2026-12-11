// @vitest-environment jsdom
import { type ConnectionResult, createClient } from "@fogon/fogond-client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { createMemoryRouter, RouterProvider } from "react-router";
import { afterEach, describe, expect, it, vi } from "vitest";
import { FogondProvider } from "../../app/connection.tsx";
import { EventStreamProvider } from "../../app/events.tsx";
import { appRoutes } from "../../app/routes.tsx";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

const TOKEN = "c".repeat(64);
const OK: ConnectionResult = {
  status: "ok",
  url: "http://127.0.0.1:4711",
  token: TOKEN,
  pid: 1,
  started_at: "2026-12-09T12:00:00Z",
};

function mount(
  provider: () => Promise<ConnectionResult>,
  health: { contract_version: string; setup_mode: boolean },
  path = "/welcome",
  start?: () => Promise<ConnectionResult>,
) {
  const fetchFn = vi.fn(async (input: RequestInfo | URL) => {
    const path = new URL(String(input)).pathname;
    if (path === "/v1/events") {
      // An open stream that stays quiet: a closed one would drop the connection and look for the daemon again.
      return new Response(new ReadableStream<Uint8Array>({ start() {} }), { status: 200 });
    }
    return path === "/v1/projects"
      ? Response.json({
          projects: [{ name: "fogon", source: "factory", path: null, chat: true }],
          warnings: [],
        })
      : Response.json(health);
  }) as unknown as typeof fetch;
  const client = createClient({ provider, fetch: fetchFn });
  const router = createMemoryRouter(appRoutes({ gallery: false }), { initialEntries: [path] });
  render(
    <FogondProvider client={client} start={start ?? null}>
      <QueryClientProvider client={new QueryClient()}>
        <EventStreamProvider>
          <RouterProvider router={router} />
        </EventStreamProvider>
      </QueryClientProvider>
    </FogondProvider>,
  );
  return { router, fetchFn };
}

describe("the welcome screen", () => {
  it("shows looking while the connection is being checked", async () => {
    mount(() => new Promise(() => {}), { contract_version: "2.0.0", setup_mode: false });
    expect(await screen.findByText("Lighting the stove…")).toBeTruthy();
  });

  it("shows not running with the command and copies it", async () => {
    const user = userEvent.setup();
    const writeText = vi.spyOn(navigator.clipboard, "writeText").mockResolvedValue();
    mount(async () => ({ status: "not_running", reason: "missing_file" }), {
      contract_version: "2.0.0",
      setup_mode: false,
    });
    expect(await screen.findByText("Start it in a terminal:")).toBeTruthy();
    expect(
      within(screen.getByRole("list", { name: "Start the daemon" })).getByText("fogond"),
    ).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Copy" }));
    expect(writeText).toHaveBeenCalledWith("fogond");
    expect(await screen.findByRole("button", { name: "Copied" })).toBeTruthy();
  });

  it("asks again every 2 seconds and connects without a reload when the daemon appears", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    let answer: ConnectionResult = { status: "not_running", reason: "missing_file" };
    const { router } = mount(async () => answer, { contract_version: "2.0.0", setup_mode: false });
    await screen.findByText("Start it in a terminal:");
    answer = OK;
    await act(async () => {
      await vi.advanceTimersByTimeAsync(2100);
    });
    await waitFor(() => expect(router.state.location.pathname).toBe("/chat/fogon"));
  });

  it("asks again when the window gets focus", async () => {
    const provider = vi.fn(
      async () => ({ status: "not_running", reason: "missing_file" }) as const,
    );
    mount(provider, { contract_version: "2.0.0", setup_mode: false });
    await screen.findByText("Start it in a terminal:");
    const before = provider.mock.calls.length;
    await act(async () => {
      window.dispatchEvent(new Event("focus"));
    });
    expect(provider.mock.calls.length).toBeGreaterThan(before);
  });

  it("shows the incompatible state and nothing else is requested", async () => {
    const { fetchFn } = mount(async () => OK, { contract_version: "1.9.0", setup_mode: false });
    expect(
      await screen.findByText("This fogond speaks API 1.9.0; this app needs 2.x"),
    ).toBeTruthy();
    expect(fetchFn).toHaveBeenCalledTimes(1);
  });

  it("keeps every route on the welcome screen in setup mode", async () => {
    const { router } = mount(
      async () => OK,
      { contract_version: "2.0.0", setup_mode: true },
      "/service",
    );
    await waitFor(() => expect(router.state.location.pathname).toBe("/welcome"));
    await router.navigate("/activity");
    await waitFor(() => expect(router.state.location.pathname).toBe("/welcome"));
  });

  it("says how to set up the kitchen in setup mode, with the command to copy", async () => {
    const user = userEvent.setup();
    const writeText = vi.spyOn(navigator.clipboard, "writeText").mockResolvedValue();
    mount(async () => OK, { contract_version: "2.0.0", setup_mode: true });
    expect(
      await screen.findByRole("heading", { level: 1, name: "Fogón has no kitchen set up yet" }),
    ).toBeTruthy();
    expect(screen.getByText("fogon init")).toBeTruthy();
    // fogond reads the kitchen when it starts: the screen says so instead of promising checks.
    expect(screen.getByText(/restart fogond/)).toBeTruthy();
    expect(screen.queryByText(/checks come next/)).toBeNull();
    // One mascot at a time: stacked under the hearth's band (below 1100 px), the moment's face steps aside.
    expect(document.querySelector("[data-welcome-face]")?.className).toMatch(
      /\bhidden\b.*\brail:flex\b/,
    );
    await user.click(screen.getByRole("button", { name: "Copy the command" }));
    expect(writeText).toHaveBeenCalledWith("fogon init");
  });

  it("offers the terminal as the only way where the app cannot start the daemon", async () => {
    mount(async () => ({ status: "not_running", reason: "missing_file" }), {
      contract_version: "2.0.0",
      setup_mode: false,
    });
    expect(await screen.findByText("Start it in a terminal:")).toBeTruthy();
    expect(screen.queryByText(/^Or /)).toBeNull();
  });

  it("says it once and lays out the way back as steps, like setup", async () => {
    mount(async () => ({ status: "not_running", reason: "missing_file" }), {
      contract_version: "2.0.0",
      setup_mode: false,
    });
    expect(
      await screen.findByRole("heading", { level: 1, name: "Fogón needs its daemon" }),
    ).toBeTruthy();
    // The title already says the daemon is not running.
    expect(screen.queryByText("Fogón's daemon is not running.")).toBeNull();
    const steps = within(screen.getByRole("list", { name: "Start the daemon" }));
    const [run, wait] = steps.getAllByRole("listitem");
    expect(run?.textContent).toContain("Start it in a terminal:");
    expect(within(run as HTMLElement).getByText("fogond")).toBeTruthy();
    expect(wait?.textContent).toContain("connects on its own");
  });

  it("explains an unsafe connection file without showing the file", async () => {
    mount(async () => ({ status: "not_running", reason: "unsafe_file" }), {
      contract_version: "2.0.0",
      setup_mode: false,
    });
    expect(await screen.findByText(/connection file looks wrong/)).toBeTruthy();
  });

  describe("starting the daemon", () => {
    const health = { contract_version: "2.0.0", setup_mode: false };
    const NONE: ConnectionResult = { status: "not_running", reason: "missing_file" };

    it("starts it once on its own and connects when it is up", async () => {
      let answer: ConnectionResult = NONE;
      const start = vi.fn(async () => {
        answer = OK;
        return OK;
      });
      const { router } = mount(async () => answer, health, "/welcome", start);
      await waitFor(() => expect(router.state.location.pathname).toBe("/chat/fogon"));
      expect(start).toHaveBeenCalledTimes(1);
    });

    it("shows why it could not start, with the log path, and offers to try again", async () => {
      const user = userEvent.setup();
      const start = vi.fn(
        async (): Promise<ConnectionResult> => ({ status: "not_running", reason: "start_timeout" }),
      );
      mount(async () => NONE, health, "/welcome", start);
      expect(await screen.findByText(/did not get ready in time/)).toBeTruthy();
      expect(screen.getByText("~/.fogon/fogond.log")).toBeTruthy();
      // The button comes first; the terminal is the other way.
      expect(screen.getByText("Or start it in a terminal:")).toBeTruthy();
      expect(start).toHaveBeenCalledTimes(1);
      await user.click(screen.getByRole("button", { name: "Start fogond" }));
      await waitFor(() => expect(start).toHaveBeenCalledTimes(2));
    });

    it("does not start over a connection file it refused", async () => {
      const start = vi.fn(async () => OK);
      mount(
        async () => ({ status: "not_running", reason: "unsafe_file" }),
        health,
        "/welcome",
        start,
      );
      await screen.findByText(/connection file looks wrong/);
      expect(start).not.toHaveBeenCalled();
    });

    it("shows no start button where the app cannot start anything", async () => {
      mount(async () => NONE, health);
      await screen.findByText("Start it in a terminal:");
      expect(screen.queryByRole("button", { name: "Start fogond" })).toBeNull();
    });
  });
});

describe("checking your stove", () => {
  const rows = () =>
    within(screen.getByRole("list", { name: "Checking your stove" }))
      .getAllByRole("listitem")
      .map((row) => [row.getAttribute("data-check"), row.textContent]);

  it("says the daemon is missing and the kitchen waits for it", async () => {
    mount(async () => ({ status: "not_running", reason: "missing_file" }), {
      contract_version: "2.0.0",
      setup_mode: false,
    });
    await screen.findByRole("heading", { level: 1, name: "Fogón needs its daemon" });
    expect(rows()).toEqual([
      ["missing", "fogondNot running"],
      ["pending", "factory.yamlRead once fogond answers"],
    ]);
    // The state is in words for a screen reader too, not only in the icon's colour.
    expect(screen.getByRole("img", { name: "Missing" })).toBeTruthy();
  });

  it("says the daemon runs and the kitchen is missing in setup mode", async () => {
    mount(async () => OK, { contract_version: "2.0.0", setup_mode: true });
    await screen.findByRole("heading", { level: 1, name: "Fogón has no kitchen set up yet" });
    expect(rows()).toEqual([
      ["ok", "fogondLocal daemon running"],
      ["missing", "factory.yamlNo kitchen set up yet"],
    ]);
  });

  it("stands the hearth beside it: the mark, the wordmark and the line, no kicker over the title", async () => {
    mount(async () => ({ status: "not_running", reason: "missing_file" }), {
      contract_version: "2.0.0",
      setup_mode: false,
    });
    const title = await screen.findByRole("heading", { level: 1, name: "Fogón needs its daemon" });
    expect(screen.getByText("One agent per project. Cooking on your machine.")).toBeTruthy();
    expect(document.querySelectorAll("[data-spark]").length).toBeGreaterThan(0);
    // Ember stands over the title; no text sits right above it.
    expect(title.parentElement?.previousElementSibling?.textContent).toBe("");
  });
});
