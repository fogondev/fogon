// @vitest-environment jsdom
import { type ConnectionResult, createClient } from "@fogon/fogond-client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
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
) {
  const fetchFn = vi.fn(async () => Response.json(health)) as unknown as typeof fetch;
  const client = createClient({ provider, fetch: fetchFn });
  const router = createMemoryRouter(appRoutes({ gallery: false }), { initialEntries: [path] });
  render(
    <FogondProvider client={client}>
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
    mount(() => new Promise(() => {}), { contract_version: "1.3.0", setup_mode: false });
    expect(await screen.findByText("Lighting the stove…")).toBeTruthy();
  });

  it("shows not running with the command and copies it", async () => {
    const user = userEvent.setup();
    const writeText = vi.spyOn(navigator.clipboard, "writeText").mockResolvedValue();
    mount(async () => ({ status: "not_running", reason: "missing_file" }), {
      contract_version: "1.3.0",
      setup_mode: false,
    });
    expect(await screen.findByText("Fogón's daemon is not running.")).toBeTruthy();
    expect(screen.getByText("fogond")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Copy" }));
    expect(writeText).toHaveBeenCalledWith("fogond");
    expect(await screen.findByRole("button", { name: "Copied" })).toBeTruthy();
  });

  it("asks again every 2 seconds and connects without a reload when the daemon appears", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    let answer: ConnectionResult = { status: "not_running", reason: "missing_file" };
    const { router } = mount(async () => answer, { contract_version: "1.3.0", setup_mode: false });
    await screen.findByText("Fogón's daemon is not running.");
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
    mount(provider, { contract_version: "1.3.0", setup_mode: false });
    await screen.findByText("Fogón's daemon is not running.");
    const before = provider.mock.calls.length;
    await act(async () => {
      window.dispatchEvent(new Event("focus"));
    });
    expect(provider.mock.calls.length).toBeGreaterThan(before);
  });

  it("shows the incompatible state and nothing else is requested", async () => {
    const { fetchFn } = mount(async () => OK, { contract_version: "2.0.0", setup_mode: false });
    expect(
      await screen.findByText("This fogond speaks API 2.0.0; this app needs 1.x"),
    ).toBeTruthy();
    expect(fetchFn).toHaveBeenCalledTimes(1);
  });

  it("keeps every route on the welcome screen in setup mode", async () => {
    const { router } = mount(
      async () => OK,
      { contract_version: "1.3.0", setup_mode: true },
      "/service",
    );
    await waitFor(() => expect(router.state.location.pathname).toBe("/welcome"));
    await router.navigate("/activity");
    await waitFor(() => expect(router.state.location.pathname).toBe("/welcome"));
  });

  it("explains an unsafe connection file without showing the file", async () => {
    mount(async () => ({ status: "not_running", reason: "unsafe_file" }), {
      contract_version: "1.3.0",
      setup_mode: false,
    });
    expect(await screen.findByText(/connection file looks wrong/)).toBeTruthy();
  });
});
