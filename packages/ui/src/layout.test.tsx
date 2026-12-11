import { fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import {
  Breadcrumb,
  Button,
  Page,
  PageHeader,
  Section,
  StatusPill,
  Tabs,
  TabsList,
  TabsTrigger,
  Toolbar,
} from "./index.ts";

describe("Page", () => {
  it("is the screen's main landmark, with the header bar before the scrolling content", () => {
    const { container } = render(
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
    // The bar is outside the body: it stays at the top while the body scrolls under it.
    const body = container.querySelector("[data-page-body]") as HTMLElement;
    expect(within(body).queryByRole("heading", { level: 1 })).toBeNull();
  });

  it("takes its gutter and maximum width from the tokens, per width", () => {
    const widths = {
      // A page of records: 1120 px, 1440 px from the ultrawide breakpoint, on the bar title's left edge.
      content: ["max-w-(--fogon-page-max)"],
      reading: ["max-w-(--fogon-page-max-reading)", "mx-auto"],
      // An operational screen fills the window: the gutter, no maximum.
      full: ["max-w-none"],
    } as const;
    for (const [width, classes] of Object.entries(widths)) {
      const { container, unmount } = render(
        <Page width={width as keyof typeof widths} align="center">
          body
        </Page>,
      );
      const column = container.querySelector("[data-page-column]");
      expect(column?.className).toContain("px-(--fogon-page-gutter)");
      for (const name of classes) {
        expect(column?.className).toContain(name);
      }
      unmount();
    }
  });

  it("starts the content on the page edge, under the bar's title, instead of centring an island", () => {
    const { container } = render(<Page>body</Page>);
    const column = container.querySelector("[data-page-column]") as HTMLElement;
    expect(column.className).not.toContain("mx-auto");
  });

  it("starts a reading page on the content column's edge, so a detail keeps its list's left edge", () => {
    const { container } = render(
      <Page width="reading" header={<PageHeader title="Developer" />}>
        body
      </Page>,
    );
    const column = container.querySelector("[data-page-column]") as HTMLElement;
    const measure = container.querySelector("[data-page-measure]") as HTMLElement;
    expect(column.className).toContain("max-w-(--fogon-page-max)");
    expect(column.className).not.toContain("max-w-(--fogon-page-max-reading)");
    expect(measure.className).toContain("var(--fogon-page-max-reading)");
    expect(measure.className).not.toContain("mx-auto");
    expect(screen.getByRole("main").dataset.pageAlign).toBe("start");
  });

  it("scrolls its body and marks when it has scrolled", () => {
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

describe("Page aside", () => {
  it("pins a named side panel right of the body, on the aside surface behind a hairline", () => {
    const { container } = render(
      <Page header={<PageHeader title="Service" />} aside={<p>the pass</p>} asideLabel="The pass">
        <p>burners</p>
      </Page>,
    );
    const aside = screen.getByRole("complementary", { name: "The pass" });
    expect(within(aside).getByText("the pass")).toBeTruthy();
    expect(aside.hasAttribute("data-page-aside")).toBe(true);
    for (const name of [
      "bg-surface-aside",
      "border-line-divider",
      "w-(--fogon-aside-width)",
      "ultra:w-(--fogon-aside-width-wide)",
    ]) {
      expect(aside.className).toContain(name);
    }
    // After the body in reading order, and outside it: the body and the aside scroll on their own.
    const body = container.querySelector("[data-page-body]") as HTMLElement;
    expect(body.contains(aside)).toBe(false);
    expect(body.compareDocumentPosition(aside) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  it("stacks the aside under the content below the rail breakpoint by default, or hides it there", () => {
    const { unmount } = render(<Page aside="the pass" asideLabel="The pass" />);
    const main = screen.getByRole("main");
    expect(main.dataset.asideBelow).toBe("stack");
    expect(main.dataset.asideFrom).toBe("rail");
    unmount();
    render(
      <Page aside="live" asideLabel="Live from the line" asideFrom="ultra" asideBelow="hidden" />,
    );
    const aside = screen.getByRole("complementary", { name: "Live from the line", hidden: true });
    expect(aside.className).toContain("hidden");
    expect(aside.className).toContain("ultra:flex");
  });

  it("stacks the aside before the content when asked: the human's call comes first on a narrow window", () => {
    const { container } = render(
      <Page aside="the pass" asideLabel="The pass" asideBelow="before">
        body
      </Page>,
    );
    const aside = screen.getByRole("complementary", { name: "The pass" });
    const body = container.querySelector("[data-page-body]") as HTMLElement;
    // First in reading order and on a narrow window; back to the right of the body from the rail breakpoint.
    expect(body.compareDocumentPosition(aside) & Node.DOCUMENT_POSITION_PRECEDING).toBeTruthy();
    expect(screen.getByRole("main").dataset.asideBelow).toBe("before");
    for (const name of ["border-b", "rail:order-last", "rail:border-l"]) {
      expect(aside.className).toContain(name);
    }
  });

  it("has no aside unless one is given", () => {
    render(<Page>body</Page>);
    expect(screen.queryByRole("complementary")).toBeNull();
    expect(screen.getByRole("main").dataset.asideBelow).toBeUndefined();
  });
});

describe("Page focus", () => {
  it("holds a page about one thing at the focus measure, centred in the pane", () => {
    const { container } = render(
      <Page width="focus" header={<PageHeader title="Developer" />}>
        body
      </Page>,
    );
    const column = container.querySelector("[data-page-column]") as HTMLElement;
    expect(column.className).toContain("max-w-(--fogon-page-max-focus)");
    expect(column.className).toContain("mx-auto");
    expect(screen.getByRole("main").dataset.pageWidth).toBe("focus");
  });

  it("puts the aside beside the content, one frame centred in the pane, instead of on the window's edge", () => {
    const { container } = render(
      <Page width="focus" aside={<p>your call</p>} asideLabel="Your call" asideBelow="hidden">
        <p>pull requests</p>
      </Page>,
    );
    const aside = screen.getByRole("complementary", { name: "Your call", hidden: true });
    const body = container.querySelector("[data-page-body]") as HTMLElement;
    const frame = container.querySelector("[data-page-frame]") as HTMLElement;
    const column = container.querySelector("[data-page-column]") as HTMLElement;
    // One scroll: the aside is in the body's frame, right after the content column, not a panel of the window.
    expect(body.contains(frame)).toBe(true);
    expect(frame.contains(aside)).toBe(true);
    expect(column.compareDocumentPosition(aside) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(frame.className).toContain("mx-auto");
    expect(frame.className).toContain("max-w-(--fogon-page-frame)");
    // A column of cards beside the content, held while the content scrolls: no band, no hairline.
    expect(aside.className).not.toContain("bg-surface-aside");
    expect(aside.className).not.toContain("border-l");
    expect(aside.className).toContain("rail:sticky");
    expect(aside.className).toContain("w-(--fogon-aside-width)");
    expect(aside.className).toContain("ultra:w-(--fogon-aside-width-wide)");
    expect(aside.className).toContain("hidden");
    expect(aside.className).toContain("rail:flex");
  });

  it("measures the frame with the aside where it stands beside, so the bar lines up with the content", () => {
    const { container } = render(
      <Page
        width="focus"
        header={<PageHeader title="The pass" />}
        aside="your call"
        asideLabel="Your call"
      >
        body
      </Page>,
    );
    const main = screen.getByRole("main");
    expect(main.className).toContain("[--fogon-page-frame:var(--fogon-page-max-focus)]");
    expect(main.className).toContain(
      "rail:[--fogon-page-frame:calc(var(--fogon-page-max-focus)+var(--fogon-aside-width)+var(--fogon-page-gutter))]",
    );
    expect(main.className).toContain(
      "ultra:[--fogon-page-frame:calc(var(--fogon-page-max-focus)+var(--fogon-aside-width-wide)+var(--fogon-page-gutter))]",
    );
    // The bar's content starts where the frame's content does: its inset grows with the margin around the frame.
    const bar = container.querySelector("[data-page-header]") as HTMLElement;
    expect(bar.className).toContain("px-[var(--fogon-page-inset,var(--fogon-page-gutter))]");
    expect(main.className).toContain("[--fogon-page-inset:max(");
  });

  it("composes a centred reading column with its aside the same way: the thread and the live feed beside it", () => {
    const { container } = render(
      <Page
        width="reading"
        align="center"
        fill
        header={<PageHeader title="Chief of Staff" />}
        footer={<p>composer</p>}
        aside="live"
        asideLabel="Live from the line"
        asideFrom="ultra"
        asideBelow="hidden"
      >
        thread
      </Page>,
    );
    const main = screen.getByRole("main");
    const frame = container.querySelector("[data-page-frame]") as HTMLElement;
    const aside = screen.getByRole("complementary", { name: "Live from the line", hidden: true });
    expect(frame.contains(aside)).toBe(true);
    expect(main.className).toContain("[--fogon-page-frame:var(--fogon-page-max-reading)]");
    expect(main.className).toContain(
      "ultra:[--fogon-page-frame:calc(var(--fogon-page-max-reading)+var(--fogon-aside-width-wide)+var(--fogon-page-gutter))]",
    );
    // The composer stays under the thread: a spacer as wide as the aside keeps it out of the aside's column.
    const footer = container.querySelector("[data-page-footer]") as HTMLElement;
    const spacer = footer.querySelector("[data-page-footer-aside]") as HTMLElement;
    expect(spacer.className).toContain("hidden");
    expect(spacer.className).toContain("ultra:block");
    expect(spacer.className).toContain("ultra:w-(--fogon-aside-width-wide)");
    // A filled page: the column runs the pane's height, the aside keeps its own.
    expect(frame.className).toContain("min-h-full");
    expect(frame.className).not.toContain("items-start");
    expect(aside.className).toContain("ultra:self-start");
  });

  it("lines the bar up with a centred reading column", () => {
    render(
      <Page width="reading" align="center" header={<PageHeader title="Chief of Staff" />}>
        thread
      </Page>,
    );
    const main = screen.getByRole("main");
    expect(main.className).toContain("[--fogon-page-frame:var(--fogon-page-max-reading)]");
    expect(main.className).toContain("[--fogon-page-inset:max(");
  });

  it("keeps every other page's bar on the gutter", () => {
    render(<Page header={<PageHeader title="Service" />}>body</Page>);
    const main = screen.getByRole("main");
    expect(main.className).toContain("[--fogon-page-inset:var(--fogon-page-gutter)]");
    expect(main.className).not.toContain("--fogon-page-frame");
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
    // The content takes the rest, so a page empty state centers in the window.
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
    const column = footer.firstElementChild as HTMLElement;
    expect(column.className).toContain("max-w-(--fogon-page-max)");
    expect(column.className).toContain("px-(--fogon-page-gutter)");
    expect((column.firstElementChild as HTMLElement).className).toContain(
      "var(--fogon-page-max-reading)",
    );
    expect(container.querySelector("[data-page-column]")?.className).not.toContain("pb-12");
  });

  it("draws the footer's edge as a hairline by default, or a fade over the content", () => {
    const { container, unmount } = render(<Page footer="bar">body</Page>);
    const footer = () => container.querySelector("[data-page-footer]") as HTMLElement;
    expect(footer().dataset.edge).toBe("border");
    expect(footer().className).toContain("border-t");
    expect(footer().className).toContain("border-line-divider");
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
  it("leaves the title to the page's hero when it has none: the breadcrumb and the status share the bar's line", () => {
    render(
      <PageHeader
        breadcrumb={
          <Breadcrumb items={[{ label: "Service", href: "/service" }, { label: "The pass" }]} />
        }
        status={<span>At the pass</span>}
      />,
    );
    expect(screen.queryByRole("heading", { level: 1 })).toBeNull();
    const trail = screen.getByRole("navigation", { name: "Breadcrumb" });
    // One line, as tall as the actions: the status sits right after the trail.
    const line = trail.parentElement as HTMLElement;
    expect(line.className).toContain("min-h-(--fogon-control-height-lg)");
    expect(within(line).getByText("At the pass")).toBeTruthy();
  });

  it("has the title, description, breadcrumb, status, actions and tabs in their places", () => {
    render(
      <PageHeader
        breadcrumb={
          <Breadcrumb items={[{ label: "The line", href: "/line" }, { label: "Developer" }]} />
        }
        title="Developer"
        description="Cooking FOGO-2"
        status={<StatusPill status="cooking">Cooking FOGO-2</StatusPill>}
        actions={<Button>Ask in the chat</Button>}
        tabs={<span>tabs here</span>}
      />,
    );
    const header = screen.getByRole("banner");
    expect(within(header).getByRole("heading", { level: 1, name: "Developer" })).toBeTruthy();
    expect(within(header).getByText("Cooking FOGO-2", { selector: "p" })).toBeTruthy();
    expect(within(header).getByRole("navigation", { name: "Breadcrumb" })).toBeTruthy();
    expect(within(header).getByRole("status").textContent).toBe("Cooking FOGO-2");
    expect(within(header).getByRole("button", { name: "Ask in the chat" })).toBeTruthy();
    expect(within(header).getByText("tabs here")).toBeTruthy();
  });

  it("is a 64 px bar across the main area, the title on the gutter and a hairline under it", () => {
    render(<PageHeader title="Service" />);
    const bar = screen.getByRole("banner");
    for (const name of [
      "min-h-(--fogon-header-height)",
      // On the gutter, or a focus page's inset (the same outside a page).
      "px-[var(--fogon-page-inset,var(--fogon-page-gutter))]",
      "border-b",
      "border-line-divider",
      "shrink-0",
    ]) {
      expect(bar.className).toContain(name);
    }
    expect(bar.hasAttribute("data-page-header")).toBe(true);
  });

  it("puts the live status right after the title, on the title's line, before the actions", () => {
    render(
      <PageHeader
        title="Service"
        status={<StatusPill status="cooking">Kitchen is hot · 4 burners on</StatusPill>}
        actions={<Button>Talk to the Chief of Staff</Button>}
      />,
    );
    const heading = screen.getByRole("heading", { level: 1, name: "Service" });
    const pill = screen.getByRole("status");
    const action = screen.getByRole("button", { name: "Talk to the Chief of Staff" });
    expect(heading.parentElement?.contains(pill)).toBe(true);
    expect(heading.compareDocumentPosition(pill) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(pill.compareDocumentPosition(action) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  it("has no status slot unless a screen fills it", () => {
    render(<PageHeader title="Activity" />);
    expect(screen.queryByRole("status")).toBeNull();
  });

  it("puts the title on a line of one height, so it sits at the same place with or without a description or actions", () => {
    const { rerender } = render(<PageHeader title="Service" actions={<Button>Filter</Button>} />);
    const line = () =>
      screen.getByRole("heading", { level: 1, name: "Service" }).parentElement as HTMLElement;
    expect(line().className).toContain("min-h-(--fogon-control-height-lg)");
    expect(line().className).toContain("items-center");
    rerender(<PageHeader title="Service" description="2 cooking · 1 waiting on you" />);
    expect(line().className).toContain("min-h-(--fogon-control-height-lg)");
    expect(within(line()).queryByText("2 cooking · 1 waiting on you")).toBeNull();
  });
});

describe("StatusPill", () => {
  it("says a live state in words with its dot; the dot pulses only while cooking", () => {
    const { rerender } = render(
      <StatusPill status="cooking">Kitchen is hot · 4 burners on</StatusPill>,
    );
    const pill = screen.getByRole("status");
    expect(pill.textContent).toBe("Kitchen is hot · 4 burners on");
    expect(pill.dataset.status).toBe("cooking");
    expect(pill.className).toContain("bg-fire-tint");
    expect(pill.className).toContain("text-fire-highlight");
    expect(pill.querySelector("[data-status-dot]")?.getAttribute("data-live")).toBe("true");
    rerender(<StatusPill status="idle">Kitchen is quiet</StatusPill>);
    expect(
      screen.getByRole("status").querySelector("[data-status-dot]")?.getAttribute("data-live"),
    ).toBe("false");
    expect(screen.getByRole("status").className).not.toContain("bg-fire-tint");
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
    expect(heading.textContent).toBe("The rail·3");
    expect(within(region).getByText("3").className).toContain("tabular-nums");
    // The reference's kicker: mono caps, tracked, faint; the count after a dot.
    for (const name of [
      "font-mono",
      "uppercase",
      "tracking-kicker",
      "text-label",
      "text-ink-faint",
    ]) {
      expect(heading.className).toContain(name);
    }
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
