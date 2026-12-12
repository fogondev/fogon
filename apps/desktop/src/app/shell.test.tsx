// @vitest-environment jsdom

import { type ConnectionResult, createClient } from "@fogon/fogond-client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { createMemoryRouter, RouterProvider } from "react-router";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FogondProvider } from "./connection.tsx";
import { EventStreamProvider } from "./events.tsx";
import { appRoutes } from "./routes.tsx";

// The shell's sidebar (odd/tasks/desktop-design-system.md, T3): an icon rail below 1100 px, a toggle (button and
// ⌘\ / Ctrl+\) whose choice persists, an overlay when the rail is expanded, and a resizable, persisted width.

const listed = vi.hoisted(() => ({
  projects: [
    { name: "alpha", source: "folder", chat: true },
    { name: "beta", source: "config", chat: false },
  ] as { name: string; source: string; chat: boolean }[],
}));

vi.mock("./projects.tsx", async (original) => ({
  ...(await original<typeof import("./projects.tsx")>()),
  useProjects: () => ({
    isSuccess: true,
    data: { projects: listed.projects, warnings: [] },
  }),
}));

// jsdom has no ResizeObserver (the sidebar's scroll fades and Radix's tooltip use it) and no matchMedia.
class ResizeObserverStub {
  observe() {}
  unobserve() {}
  disconnect() {}
}
globalThis.ResizeObserver ??= ResizeObserverStub as unknown as typeof ResizeObserver;

/** A window of `width` px: `matchMedia` answers `max-width` queries from it, and `resize` notifies listeners. */
function windowOf(initial: number) {
  let width = initial;
  const listeners = new Set<() => void>();
  const matches = (query: string) => {
    const max = /max-width:\s*([\d.]+)px/.exec(query);
    return max === null ? false : width <= Number(max[1]);
  };
  window.matchMedia = ((query: string) => ({
    get matches() {
      return matches(query);
    },
    media: query,
    onchange: null,
    addEventListener: (_: string, listener: () => void) => listeners.add(listener),
    removeEventListener: (_: string, listener: () => void) => listeners.delete(listener),
    addListener: (listener: () => void) => listeners.add(listener),
    removeListener: (listener: () => void) => listeners.delete(listener),
    dispatchEvent: () => true,
  })) as unknown as typeof window.matchMedia;
  return {
    resize(next: number) {
      width = next;
      act(() => {
        for (const listener of listeners) {
          listener();
        }
      });
    },
  };
}

/** The app at `path`, still looking for fogond (the kitchen's links are live until it knows it is closed). */
function renderAt(
  path: string,
  provider: () => Promise<ConnectionResult> = () => new Promise(() => {}),
) {
  const router = createMemoryRouter(appRoutes({ gallery: false }), { initialEntries: [path] });
  const client = createClient({
    provider,
    // fogond in setup mode: its health says so; the event stream stays open and quiet.
    fetch: (async (input: RequestInfo | URL) =>
      new URL(String(input)).pathname === "/v1/events"
        ? new Response(new ReadableStream<Uint8Array>({ start() {} }), { status: 200 })
        : Response.json({ contract_version: "2.0.0", setup_mode: true })) as typeof fetch,
  });
  render(
    <FogondProvider client={client}>
      <QueryClientProvider client={new QueryClient()}>
        <EventStreamProvider>
          <RouterProvider router={router} />
        </EventStreamProvider>
      </QueryClientProvider>
    </FogondProvider>,
  );
  return router;
}

const sidebar = () => screen.getByRole("complementary", { name: "Sidebar" });
const mode = () => sidebar().getAttribute("data-sidebar");

const OFFLINE = async (): Promise<ConnectionResult> => ({
  status: "not_running",
  reason: "missing_file",
});
const SETUP = async (): Promise<ConnectionResult> => ({
  status: "ok",
  url: "http://127.0.0.1:4711",
  token: "c".repeat(64),
  pid: 1,
  started_at: "2026-12-09T12:00:00Z",
});

const savedMatchMedia = window.matchMedia;
beforeEach(() => {
  window.localStorage.clear();
  listed.projects = [
    { name: "alpha", source: "folder", chat: true },
    { name: "beta", source: "config", chat: false },
  ];
});
afterEach(() => {
  cleanup();
  window.matchMedia = savedMatchMedia;
  window.localStorage.clear();
});

describe("the sidebar adapts to the window", () => {
  it("is expanded on a wide window, with the brand's name and the section labels", () => {
    windowOf(1440);
    renderAt("/service");
    expect(mode()).toBe("expanded");
    expect(within(sidebar()).getByText("Fogón")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Collapse sidebar" })).toBeTruthy();
  });

  it("becomes an icon rail below 1100 px, and expands again when the window grows", () => {
    const win = windowOf(1440);
    renderAt("/service");
    win.resize(1099);
    expect(mode()).toBe("rail");
    expect(screen.getByRole("button", { name: "Expand sidebar" })).toBeTruthy();
    win.resize(1100);
    expect(mode()).toBe("expanded");
  });

  it("keeps an accessible name on every rail item", () => {
    windowOf(820);
    renderAt("/service");
    expect(mode()).toBe("rail");
    const kitchen = screen.getByRole("navigation", { name: "Kitchen" });
    for (const label of ["Service", "Activity"]) {
      expect(within(kitchen).getByRole("link", { name: label })).toBeTruthy();
    }
    const projects = screen.getByRole("navigation", { name: "Projects" });
    expect(within(projects).getByRole("link", { name: "alpha" })).toBeTruthy();
    expect(within(projects).getByRole("link", { name: /^beta.*not synced/ })).toBeTruthy();
    expect(within(projects).getByRole("button", { name: "Open folder…" })).toBeTruthy();
    // A tooltip trigger merges classes as strings: the rows keep their own (a className function would be lost).
    for (const link of within(sidebar()).getAllByRole("link")) {
      expect(link.getAttribute("class")).not.toContain("=>");
    }
    expect(within(kitchen).getByRole("link", { name: "Service" }).className).toContain(
      "h-(--fogon-row-height)",
    );
    expect(
      within(kitchen).getByRole("link", { name: "Service" }).getAttribute("aria-current"),
    ).toBe("page");
    // The Ember keeps its two lines for assistive technology.
    expect(
      within(sidebar()).getByRole("link", { name: "Kitchen closed Looking for fogond" }),
    ).toBeTruthy();
    // No item is left without a name.
    for (const item of within(sidebar()).getAllByRole("link")) {
      expect(item.textContent?.trim() || item.getAttribute("aria-label")).toBeTruthy();
    }
  });

  it("shows a rail item's name in a tooltip on focus", async () => {
    windowOf(820);
    renderAt("/service");
    const user = userEvent.setup();
    const kitchen = screen.getByRole("navigation", { name: "Kitchen" });
    const link = within(kitchen).getByRole("link", { name: "Activity" });
    await user.click(document.body);
    while (document.activeElement !== link) {
      await user.tab();
    }
    expect(await screen.findByRole("tooltip", { name: "Activity" })).toBeTruthy();
  });
});

describe("the sidebar toggle", () => {
  it("collapses and expands on a wide window, and the choice persists", async () => {
    windowOf(1440);
    renderAt("/service");
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "Collapse sidebar" }));
    expect(mode()).toBe("rail");
    // The toggle keeps the focus as it moves.
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Expand sidebar" }));
    cleanup();
    renderAt("/service");
    expect(mode()).toBe("rail");
    await user.click(screen.getByRole("button", { name: "Expand sidebar" }));
    expect(mode()).toBe("expanded");
    cleanup();
    renderAt("/service");
    expect(mode()).toBe("expanded");
  });

  it("answers ⌘\\ and Ctrl+\\", async () => {
    windowOf(1440);
    renderAt("/service");
    const user = userEvent.setup();
    await user.keyboard("{Meta>}\\{/Meta}");
    expect(mode()).toBe("rail");
    await user.keyboard("{Control>}\\{/Control}");
    expect(mode()).toBe("expanded");
    // A plain backslash is typing, not the shortcut.
    await user.keyboard("\\");
    expect(mode()).toBe("expanded");
  });

  it("keeps the rail below 1100 px after a reload even when the user expanded it on a wide window", () => {
    windowOf(1000);
    window.localStorage.setItem("fogon.ui.sidebar.collapsed", "false");
    renderAt("/service");
    expect(mode()).toBe("rail");
  });
});

describe("the expanded rail overlays the content", () => {
  it("opens over the content without pushing it, and closes on Esc", async () => {
    windowOf(820);
    renderAt("/service");
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "Expand sidebar" }));
    expect(mode()).toBe("overlay");
    expect(within(sidebar()).getByText("Fogón")).toBeTruthy();
    await user.keyboard("{Escape}");
    expect(mode()).toBe("rail");
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Expand sidebar" }));
    // Opening the overlay is not a choice to remember: the rail stays after a reload.
    expect(window.localStorage.getItem("fogon.ui.sidebar.collapsed")).toBeNull();
  });

  it("closes on a click outside it and on navigation", async () => {
    windowOf(820);
    renderAt("/service");
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "Expand sidebar" }));
    expect(mode()).toBe("overlay");
    await user.click(screen.getByRole("heading", { level: 1 }));
    expect(mode()).toBe("rail");

    await user.click(screen.getByRole("button", { name: "Expand sidebar" }));
    expect(mode()).toBe("overlay");
    await user.click(
      within(screen.getByRole("navigation", { name: "Kitchen" })).getByRole("link", {
        name: "Activity",
      }),
    );
    expect(screen.getByRole("heading", { level: 1, name: "Activity" })).toBeTruthy();
    expect(mode()).toBe("rail");
  });

  it("dims the page under it with a scrim, and a click on the scrim closes it", async () => {
    windowOf(820);
    renderAt("/service");
    const user = userEvent.setup();
    expect(document.querySelector("[data-sidebar-scrim]")).toBeNull();
    await user.click(screen.getByRole("button", { name: "Expand sidebar" }));
    const scrim = document.querySelector("[data-sidebar-scrim]") as HTMLElement;
    expect(scrim).not.toBeNull();
    expect(scrim.getAttribute("aria-hidden")).toBe("true");
    // The same ink at an opacity as a dialog's overlay, fading in.
    expect(scrim.className).toContain("bg-surface-background/");
    expect(scrim.className).toContain("fogon-fade");
    await user.click(scrim);
    expect(mode()).toBe("rail");
    expect(document.querySelector("[data-sidebar-scrim]")).toBeNull();
  });

  it("has no scrim when it is docked", () => {
    windowOf(1440);
    renderAt("/service");
    expect(document.querySelector("[data-sidebar-scrim]")).toBeNull();
  });

  it("toggles with the shortcut too", async () => {
    windowOf(820);
    renderAt("/service");
    const user = userEvent.setup();
    await user.keyboard("{Control>}\\{/Control}");
    expect(mode()).toBe("overlay");
    await user.keyboard("{Control>}\\{/Control}");
    expect(mode()).toBe("rail");
  });
});

describe("the sidebar width", () => {
  const separator = () => screen.getByRole("separator", { name: "Resize sidebar" });

  it("is 240 px by default and resizes with the arrow keys between 200 and 320 px, persisted", async () => {
    windowOf(1440);
    renderAt("/service");
    const user = userEvent.setup();
    expect(separator().getAttribute("aria-valuenow")).toBe("240");
    expect(separator().getAttribute("aria-valuemin")).toBe("200");
    expect(separator().getAttribute("aria-valuemax")).toBe("320");
    separator().focus();
    await user.keyboard("{ArrowRight}");
    expect(separator().getAttribute("aria-valuenow")).toBe("248");
    expect(sidebar().style.width).toBe("248px");
    await user.keyboard("{ArrowLeft}{ArrowLeft}");
    expect(separator().getAttribute("aria-valuenow")).toBe("232");
    await user.keyboard("{End}");
    expect(separator().getAttribute("aria-valuenow")).toBe("320");
    await user.keyboard("{ArrowRight}");
    expect(separator().getAttribute("aria-valuenow")).toBe("320");
    await user.keyboard("{Home}");
    expect(separator().getAttribute("aria-valuenow")).toBe("200");
    await user.keyboard("{ArrowLeft}");
    expect(separator().getAttribute("aria-valuenow")).toBe("200");
    expect(window.localStorage.getItem("fogon.ui.sidebar.width")).toBe("200");
    cleanup();
    renderAt("/service");
    expect(separator().getAttribute("aria-valuenow")).toBe("200");
  });

  it("follows a drag of its edge and keeps the width", () => {
    windowOf(1440);
    renderAt("/service");
    fireEvent.pointerDown(separator(), { clientX: 240, pointerId: 1, button: 0 });
    fireEvent.pointerMove(separator(), { clientX: 290, pointerId: 1 });
    expect(separator().getAttribute("aria-valuenow")).toBe("290");
    fireEvent.pointerMove(separator(), { clientX: 900, pointerId: 1 });
    expect(separator().getAttribute("aria-valuenow")).toBe("320");
    fireEvent.pointerUp(separator(), { clientX: 900, pointerId: 1 });
    expect(window.localStorage.getItem("fogon.ui.sidebar.width")).toBe("320");
  });

  it("ignores a stored width it cannot use", () => {
    windowOf(1440);
    window.localStorage.setItem("fogon.ui.sidebar.width", "wide");
    renderAt("/service");
    expect(separator().getAttribute("aria-valuenow")).toBe("240");
    cleanup();
    window.localStorage.setItem("fogon.ui.sidebar.width", "9000");
    renderAt("/service");
    expect(separator().getAttribute("aria-valuenow")).toBe("320");
  });

  it("has no resize handle on the rail", () => {
    windowOf(820);
    renderAt("/service");
    expect(screen.queryByRole("separator", { name: "Resize sidebar" })).toBeNull();
  });
});

describe("the sidebar's order", () => {
  it("puts the kitchen above the projects, and only the projects scroll", () => {
    windowOf(1100);
    listed.projects = Array.from({ length: 14 }, (_, index) => ({
      name: `project-${index}`,
      source: "folder",
      chat: true,
    }));
    renderAt("/service");
    const kitchen = screen.getByRole("navigation", { name: "Kitchen" });
    const projects = screen.getByRole("navigation", { name: "Projects" });
    expect(
      kitchen.compareDocumentPosition(projects) & Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
    // However many projects there are, the four destinations never scroll out of view.
    expect(kitchen.closest(".fogon-scroll-fade")).toBeNull();
    expect(
      within(projects).getByRole("link", { name: "project-13" }).closest(".fogon-scroll-fade"),
    ).not.toBeNull();
  });
});

describe("the sidebar while the kitchen is closed", () => {
  const SECTIONS = ["Service", "Activity"];

  for (const [name, provider, reason] of [
    ["offline", OFFLINE, "Start fogond first"],
    ["in setup", SETUP, "Set up the kitchen first"],
  ] as const) {
    it(`turns the kitchen's links off ${name}, says why, and hides Projects' +`, async () => {
      windowOf(1440);
      renderAt("/welcome", provider);
      const user = userEvent.setup();
      const kitchen = screen.getByRole("navigation", { name: "Kitchen" });
      await waitFor(() =>
        expect(
          within(kitchen).getByRole("link", { name: "Service" }).getAttribute("aria-disabled"),
        ).toBe("true"),
      );
      for (const label of SECTIONS) {
        const item = within(kitchen).getByRole("link", { name: label });
        expect(item.getAttribute("aria-disabled")).toBe("true");
        expect(item.getAttribute("href")).toBeNull();
      }
      expect(screen.queryByRole("button", { name: "Open folder…" })).toBeNull();
      // A click goes nowhere; the reason shows on hover or focus.
      await user.click(within(kitchen).getByRole("link", { name: "Activity" }));
      expect(screen.queryByRole("heading", { level: 1, name: "Activity" })).toBeNull();
      const activity = within(kitchen).getByRole("link", { name: "Activity" });
      await user.click(document.body);
      while (document.activeElement !== activity) {
        await user.tab();
      }
      expect(await screen.findByRole("tooltip", { name: reason })).toBeTruthy();
      // The footer's "Kitchen closed" card says why and leads to the screen that says how to open it.
      expect(
        within(sidebar())
          .getByRole("link", { name: `Kitchen closed ${reason}` })
          .getAttribute("href"),
      ).toBe("/welcome");
    });
  }

  it("keeps the kitchen's links live while it is still looking for fogond", () => {
    windowOf(1440);
    renderAt("/service");
    const kitchen = screen.getByRole("navigation", { name: "Kitchen" });
    expect(within(kitchen).getByRole("link", { name: "Activity" }).getAttribute("href")).toBe(
      "/activity",
    );
    expect(screen.getByRole("button", { name: "Open folder…" })).toBeTruthy();
  });
});

describe("the sidebar's Open a folder row", () => {
  it("is left out where the page itself asks for a folder, and starts on the rows' edge elsewhere", () => {
    windowOf(1440);
    listed.projects = [];
    const router = renderAt("/chat");
    const projects = () => screen.getByRole("navigation", { name: "Projects" });
    expect(within(projects()).queryByRole("button", { name: "Open a folder" })).toBeNull();
    act(() => {
      void router.navigate("/service");
    });
    const row = within(projects()).getByRole("button", { name: "Open a folder" });
    expect(row.className).toContain("justify-start");
  });
});

describe("the zoom in the sidebar footer", () => {
  it("names the level, zooms in from its menu, keeps the level and goes back to 100 %", async () => {
    windowOf(1440);
    renderAt("/service");
    const user = userEvent.setup();
    await user.click(within(sidebar()).getByRole("button", { name: "Zoom: 100%" }));
    const menu = await screen.findByRole("menu", { name: "Zoom: 100%" });
    expect(within(menu).getByRole("menuitem", { name: /Actual size/ })).toHaveProperty(
      "dataset.disabled",
      "",
    );
    await user.click(within(menu).getByRole("menuitem", { name: /Zoom in/ }));
    expect(window.localStorage.getItem("fogon.ui.zoom")).toBe("1.1");
    const zoomed = within(sidebar()).getByRole("button", { name: "Zoom: 110%" });
    await user.click(zoomed);
    await user.click(await screen.findByRole("menuitem", { name: /Actual size/ }));
    expect(window.localStorage.getItem("fogon.ui.zoom")).toBe("1");
    expect(within(sidebar()).getByRole("button", { name: "Zoom: 100%" })).toBeTruthy();
  });

  it("stays in the footer on the rail", () => {
    windowOf(820);
    renderAt("/service");
    expect(mode()).toBe("rail");
    expect(within(sidebar()).getByRole("button", { name: "Zoom: 100%" })).toBeTruthy();
  });
});

describe("the version in the sidebar footer", () => {
  const shown = `${__FOGON_VERSION__} (${__FOGON_COMMIT__})`;

  it("names the app's version and the commit it was built from", () => {
    windowOf(1440);
    renderAt("/service");
    const line = within(sidebar()).getByText(shown).parentElement;
    expect(line?.textContent).toBe(`Fogón version ${shown}`);
  });

  it("is not on the rail", () => {
    windowOf(820);
    renderAt("/service");
    expect(mode()).toBe("rail");
    expect(within(sidebar()).queryByText(shown)).toBeNull();
  });
});
