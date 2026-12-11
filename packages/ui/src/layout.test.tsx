import { fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import {
  Breadcrumb,
  Button,
  Page,
  PageHeader,
  Section,
  Tabs,
  TabsList,
  TabsTrigger,
  Toolbar,
} from "./index.ts";

describe("Page", () => {
  it("is the screen's main landmark, with the header before the content", () => {
    render(
      <Page header={<PageHeader title="Activity" />}>
        <p>runs</p>
      </Page>,
    );
    const main = screen.getByRole("main");
    const heading = within(main).getByRole("heading", { level: 1, name: "Activity" });
    const content = within(main).getByText("runs");
    expect(
      heading.compareDocumentPosition(content) & Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
  });

  it("takes its gutter and maximum width from the tokens, per width", () => {
    const widths = {
      content: "max-w-(--fogon-page-max)",
      reading: "max-w-(--fogon-page-max-reading)",
      full: "max-w-none",
    } as const;
    for (const [width, maxClass] of Object.entries(widths)) {
      const { container, unmount } = render(
        <Page width={width as keyof typeof widths} align="center">
          body
        </Page>,
      );
      const column = container.querySelector("[data-page-column]");
      expect(column?.className).toContain("px-(--fogon-page-gutter)");
      expect(column?.className).toContain(maxClass);
      unmount();
    }
  });

  it("starts a reading page on the content column's edge, so a detail keeps its list's left edge", () => {
    const { container } = render(
      <Page width="reading" header={<PageHeader title="Developer" />}>
        body
      </Page>,
    );
    const column = container.querySelector("[data-page-column]") as HTMLElement;
    const measure = container.querySelector("[data-page-measure]") as HTMLElement;
    // The column is the content column (centered the same as a list page); the measure inside it starts on its edge.
    expect(column.className).toContain("max-w-(--fogon-page-max)");
    expect(column.className).not.toContain("max-w-(--fogon-page-max-reading)");
    expect(measure.className).toContain("var(--fogon-page-max-reading)");
    expect(measure.className).not.toContain("mx-auto");
    expect(within(measure).getByRole("heading", { level: 1, name: "Developer" })).toBeTruthy();
    expect(screen.getByRole("main").dataset.pageAlign).toBe("start");
  });

  it("scrolls its body and marks when it has scrolled, so a sticky header can draw its edge", () => {
    const { container } = render(<Page>body</Page>);
    const body = container.querySelector("[data-page-body]") as HTMLElement;
    const main = screen.getByRole("main");
    expect(body.className).toContain("overflow-y-auto");
    expect(main.dataset.scrolled).toBe("false");
    body.scrollTop = 40;
    fireEvent.scroll(body);
    expect(main.dataset.scrolled).toBe("true");
    body.scrollTop = 0;
    fireEvent.scroll(body);
    expect(main.dataset.scrolled).toBe("false");
  });
});

describe("Page fill and footer", () => {
  it("fills the pane with its column when asked, without the bottom padding", () => {
    const { container, unmount } = render(<Page>body</Page>);
    const column = () => container.querySelector("[data-page-column]") as HTMLElement;
    expect(column().className).toContain("pb-12");
    expect(column().className).not.toContain("min-h-full");
    unmount();
    const filled = render(<Page fill>body</Page>);
    const filledColumn = filled.container.querySelector("[data-page-column]") as HTMLElement;
    expect(filledColumn.className).toContain("min-h-full");
    expect(filledColumn.className).not.toContain("pb-12");
    // The content after the header takes the rest, so a page empty state centers in the window.
    expect((filledColumn.lastElementChild as HTMLElement).className).toContain("flex-1");
  });

  it("pins its footer under the scrolling body, aligned to the page column", () => {
    const { container } = render(
      <Page width="reading" footer={<button type="button">Send</button>}>
        <p>thread</p>
      </Page>,
    );
    const main = screen.getByRole("main");
    const body = main.querySelector("[data-page-body]") as HTMLElement;
    const footer = main.querySelector("[data-page-footer]") as HTMLElement;
    expect(within(body).queryByRole("button", { name: "Send" })).toBeNull();
    expect(within(footer).getByRole("button", { name: "Send" })).toBeTruthy();
    expect(body.compareDocumentPosition(footer) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(footer.className).toContain("shrink-0");
    // The footer lines up with the body: the content column, then the reading measure on its left edge.
    const column = footer.firstElementChild as HTMLElement;
    expect(column.className).toContain("max-w-(--fogon-page-max)");
    expect(column.className).toContain("px-(--fogon-page-gutter)");
    expect((column.firstElementChild as HTMLElement).className).toContain(
      "var(--fogon-page-max-reading)",
    );
    // A page with a footer fills the pane: its body ends at the footer, with no gap of its own.
    expect(container.querySelector("[data-page-column]")?.className).not.toContain("pb-12");
  });

  it("draws the footer's edge as a border by default, or a fade over the content", () => {
    const { container, unmount } = render(<Page footer="bar">body</Page>);
    const footer = () => container.querySelector("[data-page-footer]") as HTMLElement;
    expect(footer().dataset.edge).toBe("border");
    expect(footer().className).toContain("border-t");
    unmount();
    const faded = render(
      <Page footer="composer" footerEdge="fade">
        body
      </Page>,
    );
    const fadeFooter = faded.container.querySelector("[data-page-footer]") as HTMLElement;
    expect(fadeFooter.dataset.edge).toBe("fade");
    expect(fadeFooter.className).not.toContain("border-t");
  });
});

describe("PageHeader", () => {
  it("has the title, description, breadcrumb, actions and tabs in their places", () => {
    render(
      <PageHeader
        breadcrumb={
          <Breadcrumb items={[{ label: "The line", href: "/line" }, { label: "Developer" }]} />
        }
        title="Developer"
        description="Cooking FOGO-2"
        actions={<Button>Ask in the chat</Button>}
        tabs={<span>tabs here</span>}
      />,
    );
    const header = screen.getByRole("banner");
    expect(within(header).getByRole("heading", { level: 1, name: "Developer" })).toBeTruthy();
    expect(within(header).getByText("Cooking FOGO-2")).toBeTruthy();
    expect(within(header).getByRole("navigation", { name: "Breadcrumb" })).toBeTruthy();
    expect(within(header).getByRole("button", { name: "Ask in the chat" })).toBeTruthy();
    expect(within(header).getByText("tabs here")).toBeTruthy();
  });

  it("puts the title on a line of one height, so it sits at the same place with or without a description or actions", () => {
    const { rerender } = render(<PageHeader title="Service" actions={<Button>Filter</Button>} />);
    const line = () =>
      screen.getByRole("heading", { level: 1, name: "Service" }).parentElement as HTMLElement;
    expect(line().className).toContain("min-h-(--fogon-control-height-lg)");
    expect(line().className).toContain("items-center");
    rerender(<PageHeader title="Service" description="2 cooking · 1 waiting on you" />);
    expect(line().className).toContain("min-h-(--fogon-control-height-lg)");
    // The description sits under the title's line, not inside it.
    expect(within(line()).queryByText("2 cooking · 1 waiting on you")).toBeNull();
  });

  it("sticks to the top of the page body only when asked", () => {
    const { rerender } = render(<PageHeader title="Service" />);
    expect(screen.getByRole("banner").className).not.toContain("sticky");
    rerender(<PageHeader title="Service" sticky />);
    expect(screen.getByRole("banner").className).toContain("sticky");
    expect(screen.getByRole("banner").className).toContain("z-(--fogon-z-sticky)");
  });

  it("edges a sticky header with a fade once the page scrolls, never a line", () => {
    render(<PageHeader title="Chief of Staff" sticky />);
    const header = screen.getByRole("banner").className;
    expect(header).toContain("after:bg-linear-to-b");
    expect(header).toContain("group-data-[scrolled=true]/page:after:opacity-100");
    expect(header).not.toContain("border-b");
  });
});

describe("Breadcrumb", () => {
  it("is a named navigation with an ordered list; the last item is the current page", () => {
    render(
      <Breadcrumb
        items={[
          { label: "Service", href: "/service" },
          { label: "FOGO-1", href: "/pass/FOGO-1" },
        ]}
      />,
    );
    const nav = screen.getByRole("navigation", { name: "Breadcrumb" });
    const items = within(nav).getAllByRole("listitem");
    expect(items).toHaveLength(2);
    expect(within(nav).getByRole("link", { name: "Service" }).getAttribute("href")).toBe(
      "/service",
    );
    // The current page is text, not a link to itself.
    expect(within(nav).queryByRole("link", { name: "FOGO-1" })).toBeNull();
    expect(within(nav).getByText("FOGO-1").getAttribute("aria-current")).toBe("page");
  });

  it("draws links with the app's router through renderLink", () => {
    render(
      <Breadcrumb
        items={[{ label: "The brigade", href: "/brigade" }, { label: "Developer" }]}
        renderLink={({ href, className, children }) => (
          <a href={`#${href}`} className={className} data-router-link>
            {children}
          </a>
        )}
      />,
    );
    const link = screen.getByRole("link", { name: "The brigade" });
    expect(link.getAttribute("href")).toBe("#/brigade");
    expect(link.hasAttribute("data-router-link")).toBe(true);
  });
});

describe("Section", () => {
  it("is a region named by its heading, with a count and actions", () => {
    render(
      <Section title="The rail" count={3} actions={<Button size="sm">Fire one</Button>}>
        <p>orders</p>
      </Section>,
    );
    const region = screen.getByRole("region", { name: /The rail/ });
    const heading = within(region).getByRole("heading", { level: 2 });
    expect(heading.textContent).toBe("The rail3");
    expect(within(region).getByText("3").className).toContain("tabular-nums");
    expect(within(region).getByRole("button", { name: "Fire one" })).toBeTruthy();
    expect(within(region).getByText("orders")).toBeTruthy();
  });

  it("has no count when none is given", () => {
    render(<Section title="Stats">body</Section>);
    expect(screen.getByRole("heading", { level: 2 }).textContent).toBe("Stats");
  });
});

describe("Toolbar", () => {
  it("is a named group of filters, with the actions apart and wrapping cleanly", () => {
    render(
      <Toolbar label="Filters" actions={<Button>Export</Button>}>
        <Button>One</Button>
        <Button>Two</Button>
      </Toolbar>,
    );
    const group = screen.getByRole("group", { name: "Filters" });
    expect(group.className).toContain("flex-wrap");
    expect(within(group).getAllByRole("button")).toHaveLength(3);
    const actions = within(group).getByRole("button", { name: "Export" }).parentElement;
    expect(actions?.hasAttribute("data-toolbar-actions")).toBe(true);
  });
});

describe("Tabs, header variant", () => {
  it("aligns the first tab with the page edge and keeps arrow-key navigation", async () => {
    const user = userEvent.setup();
    render(
      <Tabs defaultValue="runs">
        <TabsList variant="header" aria-label="Views">
          <TabsTrigger value="runs">Runs</TabsTrigger>
          <TabsTrigger value="stats">Stats</TabsTrigger>
        </TabsList>
      </Tabs>,
    );
    const list = screen.getByRole("tablist", { name: "Views" });
    expect(list.dataset.variant).toBe("header");
    const runs = screen.getByRole("tab", { name: "Runs" });
    await user.click(runs);
    await user.keyboard("{ArrowRight}");
    expect(screen.getByRole("tab", { name: "Stats" }).getAttribute("aria-selected")).toBe("true");
  });
});
