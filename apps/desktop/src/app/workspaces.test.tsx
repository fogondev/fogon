// @vitest-environment jsdom

import { createClient } from "@fogon/fogond-client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { createMemoryRouter, RouterProvider } from "react-router";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FogondProvider } from "./connection.tsx";
import { EventStreamProvider } from "./events.tsx";
import { appRoutes } from "./routes.tsx";

// The workspace selector at the top of the sidebar (D140, T1.4): hidden while `default` is the only workspace,
// the projects follow the chosen one, and the choice is kept.

// The themed select (Radix) asks the DOM for what jsdom lacks.
Element.prototype.hasPointerCapture ??= () => false;
Element.prototype.setPointerCapture ??= () => {};
Element.prototype.releasePointerCapture ??= () => {};
Element.prototype.scrollIntoView ??= () => {};
class ResizeObserverStub {
  observe() {}
  unobserve() {}
  disconnect() {}
}
globalThis.ResizeObserver ??= ResizeObserverStub as unknown as typeof ResizeObserver;

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: vi.fn() }));

beforeEach(() => {
  window.matchMedia = ((query: string) => ({
    matches: false,
    media: query,
    onchange: null,
    addEventListener: () => {},
    removeEventListener: () => {},
    addListener: () => {},
    removeListener: () => {},
    dispatchEvent: () => true,
  })) as unknown as typeof window.matchMedia;
  window.localStorage.clear();
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  window.localStorage.clear();
});

type Json = Record<string, unknown>;

const project = (name: string, workspace: string): Json => ({
  name,
  workspace,
  path: `/Users/me/${name}`,
  source: "folder",
  repos: [{ url: `https://github.com/acme/${name}`, home: true }],
  base_branch: "develop",
  synced: true,
  chat: true,
});

const ALL = [project("alpha", "default"), project("beta", "default"), project("shop", "acme")];

function mount(workspaces: string[], path = "/chat/alpha") {
  const requests: string[] = [];
  const fetchFn = vi.fn(async (input: RequestInfo | URL) => {
    const url = new URL(String(input));
    requests.push(`${url.pathname}${url.search}`);
    if (url.pathname === "/v1/health") {
      return Response.json({ contract_version: "2.1.0", setup_mode: false });
    }
    if (url.pathname === "/v1/events") {
      return new Response(new ReadableStream<Uint8Array>({ start() {} }), { status: 200 });
    }
    if (url.pathname === "/v1/kitchen/state") {
      return Response.json({
        agents_active: 0,
        waiting_at_pass: false,
        task_blocked: false,
        stations: [],
      });
    }
    if (url.pathname === "/v1/workspaces") {
      return Response.json({ workspaces: workspaces.map((name) => ({ name })) });
    }
    if (url.pathname === "/v1/projects") {
      const wanted = url.searchParams.get("workspace");
      const projects = ALL.filter((p) => wanted === null || p.workspace === wanted);
      return Response.json({ projects, warnings: [] });
    }
    if (/^\/v1\/chat\/[a-z-]+$/.test(url.pathname)) {
      return Response.json({ project: "x", agent: "fogon", chats: [] });
    }
    return Response.json({ error: { code: "not_found", message: "x" } }, { status: 404 });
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
  return { requests, router };
}

const projectsNav = () => screen.findByRole("navigation", { name: "Projects" });
const selector = () => screen.queryByRole("combobox", { name: "Workspace" });

describe("the workspace selector", () => {
  it("is hidden while default is the only workspace, and the projects are asked for as before", async () => {
    const { requests } = mount(["default"]);
    const nav = await projectsNav();
    await within(nav).findByRole("link", { name: /alpha/ });
    expect(requests).toContain("/v1/workspaces");
    expect(selector()).toBeNull();
    expect(requests).toContain("/v1/projects");
    expect(requests.some((r) => r.includes("workspace="))).toBe(false);
  });

  it("is shown with two workspaces, on the one chosen, and lists only its projects", async () => {
    mount(["default", "acme"]);
    const nav = await projectsNav();
    await within(nav).findByRole("link", { name: /alpha/ });
    const trigger = await screen.findByRole("combobox", { name: "Workspace" });
    expect(trigger.textContent).toContain("default");
    expect(within(nav).queryByRole("link", { name: /shop/ })).toBeNull();
  });

  it("switching lists the other workspace's projects and opens its first one", async () => {
    const user = userEvent.setup();
    const { requests, router } = mount(["default", "acme"]);
    await within(await projectsNav()).findByRole("link", { name: /alpha/ });
    await user.click(await screen.findByRole("combobox", { name: "Workspace" }));
    await user.click(await screen.findByRole("option", { name: "acme" }));
    const nav = await projectsNav();
    await within(nav).findByRole("link", { name: /shop/ });
    expect(within(nav).queryByRole("link", { name: /alpha/ })).toBeNull();
    expect(requests).toContain("/v1/projects?workspace=acme");
    await waitFor(() => expect(router.state.location.pathname).toBe("/chat/shop"));
  });

  it("keeps the choice: the next start opens in that workspace", async () => {
    const user = userEvent.setup();
    mount(["default", "acme"]);
    await user.click(await screen.findByRole("combobox", { name: "Workspace" }));
    await user.click(await screen.findByRole("option", { name: "acme" }));
    await waitFor(() => expect(window.localStorage.getItem("fogon.workspace")).toBe("acme"));
    cleanup();
    mount(["default", "acme"], "/chat");
    const nav = await projectsNav();
    await within(nav).findByRole("link", { name: /shop/ });
    expect(within(nav).queryByRole("link", { name: /alpha/ })).toBeNull();
  });

  it("falls back to default when the kept workspace is gone", async () => {
    window.localStorage.setItem("fogon.workspace", "gone");
    mount(["default", "acme"]);
    const nav = await projectsNav();
    await within(nav).findByRole("link", { name: /alpha/ });
    const trigger = await screen.findByRole("combobox", { name: "Workspace" });
    expect(trigger.textContent).toContain("default");
  });

  it("goes to the empty state when the workspace has no project", async () => {
    const user = userEvent.setup();
    const { router } = mount(["default", "empty"]);
    await within(await projectsNav()).findByRole("link", { name: /alpha/ });
    await user.click(await screen.findByRole("combobox", { name: "Workspace" }));
    await user.click(await screen.findByRole("option", { name: "empty" }));
    await waitFor(() => expect(router.state.location.pathname).toBe("/chat"));
    expect(await screen.findByText("No projects yet")).toBeTruthy();
  });
});
