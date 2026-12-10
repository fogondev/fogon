// @vitest-environment jsdom

import { createClient } from "@fogon/fogond-client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { createMemoryRouter, RouterProvider } from "react-router";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FogondProvider } from "./connection.tsx";
import { EventStreamProvider } from "./events.tsx";
import { appRoutes } from "./routes.tsx";

// The shell's sidebar (odd/tasks/desktop-design-system.md, T3): an icon rail below 1100 px, a toggle (button and
// ⌘\ / Ctrl+\) whose choice persists, an overlay when the rail is expanded, and a resizable, persisted width.

vi.mock("./projects.tsx", async (original) => ({
  ...(await original<typeof import("./projects.tsx")>()),
  useProjects: () => ({
    isSuccess: true,
    data: {
      projects: [
        { name: "alpha", source: "folder", chat: true },
        { name: "beta", source: "config", chat: false },
      ],
      warnings: [],
    },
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

function renderAt(path: string) {
  const router = createMemoryRouter(appRoutes({ gallery: false }), { initialEntries: [path] });
  const client = createClient({
    provider: async () => ({ status: "not_running", reason: "missing_file" }),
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

const savedMatchMedia = window.matchMedia;
beforeEach(() => window.localStorage.clear());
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
    for (const label of ["Service", "The line", "Activity", "Brigade"]) {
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
    expect(within(kitchen).getByRole("link", { name: "Service" }).className).toContain("h-8");
    expect(
      within(kitchen).getByRole("link", { name: "Service" }).getAttribute("aria-current"),
    ).toBe("page");
    // The Ember keeps its caption for assistive technology.
    expect(within(sidebar()).getByRole("link", { name: "Kitchen closed" })).toBeTruthy();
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
