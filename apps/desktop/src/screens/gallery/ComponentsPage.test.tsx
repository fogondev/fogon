import { cleanup, render } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { ComponentsPage, FIXTURE_NAMES } from "./ComponentsPage.tsx";

// jsdom has no ResizeObserver or pointer capture, which Radix's scroll area and toast use.
globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.hasPointerCapture ??= () => false;
Element.prototype.scrollIntoView ??= () => {};

afterEach(cleanup);

describe("the components gallery page (AC8, AC9c)", () => {
  it("has a fixture for every base component", () => {
    for (const name of [
      "buttons",
      "icon-buttons",
      "inputs",
      "checkbox",
      "chips",
      "cards",
      "tabs",
      "tooltip",
      "dialog",
      "confirm-dialog",
      "toast",
      "scroll-area",
      "skeleton",
      "empty-state",
      "feedback",
      "headings",
      "header-tabs",
      "page",
      "page-header",
      "breadcrumb",
      "section",
      "toolbar",
      "segmented-control",
      "select",
      "search-input",
      "date-range-picker",
      "timestamp",
      "labels",
      "status-badge",
      "status-dot",
      "station-avatar",
      "monogram",
      "issue-link",
      "kbd",
      "list",
      "list-skeleton",
      "data-table",
      "data-table-states",
      "stat-card",
      "key-value",
      "code-snippet",
      "timeline",
      "sheet",
      "disclosure",
      "menu",
      "outside-link",
      "code-block",
      "side-panel",
      "list-row-body",
      "list-columns",
      "data-table-title",
      "inline-warning",
      "day-separator",
      "hover-time",
      "path-text",
      "steps",
      "station-state",
      "page-footer",
      "page-fill",
    ]) {
      expect(FIXTURE_NAMES).toContain(name);
    }
  });

  it("renders the whole page, and each fixture alone", () => {
    const page = render(<ComponentsPage fixture={null} />);
    expect(page.container.querySelectorAll("[data-fixture-name]")).toHaveLength(
      FIXTURE_NAMES.length,
    );
    page.unmount();
    for (const name of FIXTURE_NAMES) {
      const alone = render(<ComponentsPage fixture={name} />);
      expect(alone.container.querySelector(`[data-fixture-name="${name}"]`)).not.toBeNull();
      alone.unmount();
    }
  });

  it("falls back to the whole page for an unknown fixture", () => {
    const page = render(<ComponentsPage fixture="nope" />);
    expect(page.container.querySelectorAll("[data-fixture-name]")).toHaveLength(
      FIXTURE_NAMES.length,
    );
  });
});
