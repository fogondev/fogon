import { render, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import {
  CellValue,
  DataTable,
  type DataTableColumn,
  InlineWarning,
  List,
  ListColumns,
  ListRow,
} from "./index.ts";

describe("ListRow with a body", () => {
  it("draws the body under the row, outside its link, and grows to fit", () => {
    render(
      <List label="Pull requests">
        <ListRow
          href="/pass/FOGO-1"
          leading={<span>icon</span>}
          title="Waitlist API"
          description="fogondev/fogon #41"
          trailing={<span>CI passing</span>}
          body={<button type="button">Copy the command</button>}
        />
      </List>,
    );
    const item = screen.getByRole("listitem");
    const link = within(item).getByRole("link");
    const action = within(item).getByRole("button", { name: "Copy the command" });
    expect(link.contains(action)).toBe(false);
    expect(link.compareDocumentPosition(action) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(item.className).not.toContain("h-(--fogon-row-height");
    expect(item.dataset.body).toBe("true");
    // The row's link stays the item's first child: the list's arrow keys move between links.
    expect(item.firstElementChild).toBe(link);
    // The title wraps instead of being cut, and the trailing content moves under it on a narrow row.
    expect(within(link).getByText("Waitlist API").className).not.toContain("truncate");
  });

  it("is tall with nothing under it when the body is null, like its neighbours", () => {
    render(
      <List label="Pull requests">
        <ListRow title="Waitlist API" body={null} />
      </List>,
    );
    const item = screen.getByRole("listitem");
    expect(item.dataset.body).toBe("true");
    expect(item.children).toHaveLength(1);
  });

  it("stays a fixed-height row without a body", () => {
    render(
      <List label="Rail">
        <ListRow title="FOGO-4" />
      </List>,
    );
    expect(screen.getByRole("listitem").className).toContain("h-(--fogon-row-height)");
  });
});

describe("ListRow data attributes", () => {
  it("passes data-* attributes to the row's target, so a screen can find it again", () => {
    render(
      <List label="Rail">
        <ListRow title="FOGO-4" onSelect={() => {}} data-issue-row="rail:FOGO-4" />
        <ListRow title="FOGO-5" href="/pass/FOGO-5" data-issue-row="pass:FOGO-5" />
      </List>,
    );
    expect(screen.getByRole("button", { name: "FOGO-4" }).dataset.issueRow).toBe("rail:FOGO-4");
    expect(screen.getByRole("link", { name: "FOGO-5" }).dataset.issueRow).toBe("pass:FOGO-5");
  });
});

describe("ListColumns", () => {
  it("names the columns over the rows for the eyes only, each at its width", () => {
    const { container } = render(
      <ListColumns
        leading="w-7"
        title="Station"
        columns={[
          { label: "Provider", width: "w-28" },
          { label: "Runtime", width: "w-20" },
        ]}
        chevron
      />,
    );
    const strip = container.firstElementChild as HTMLElement;
    expect(strip.getAttribute("aria-hidden")).toBe("true");
    expect(strip.textContent).toBe("StationProviderRuntime");
    expect(screen.getByText("Provider").className).toContain("w-28");
    expect(screen.getByText("Runtime").className).toContain("w-20");
  });
});

interface Gate {
  gate: string;
  median: string | null;
  rejections: number;
}

const GATES: Gate[] = [
  { gate: "Integration", median: "12m 4s", rejections: 1 },
  { gate: "QA", median: null, rejections: 0 },
];

const GATE_COLUMNS: DataTableColumn<Gate>[] = [
  { key: "gate", header: "Gate", cell: (g) => g.gate, grow: true },
  { key: "median", header: "Median", cell: (g) => <CellValue value={g.median} />, align: "end" },
  {
    key: "rejections",
    header: "Rejections",
    cell: (g) => g.rejections,
    align: "end",
    priority: "low",
  },
];

describe("DataTable title, missing values and hide widths", () => {
  it("shows a visible title over the table; the caption already names it for a screen reader", () => {
    render(
      <DataTable
        label="Time per gate"
        title="Time per gate"
        columns={GATE_COLUMNS}
        rows={GATES}
        rowKey={(g) => g.gate}
      />,
    );
    const table = screen.getByRole("table", { name: "Time per gate" });
    const title = screen.getByText("Time per gate", { selector: "p" });
    expect(title.getAttribute("aria-hidden")).toBe("true");
    expect(title.compareDocumentPosition(table) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  it("shows a faint dash for a missing value, so nothing never reads as a zero", () => {
    render(<DataTable label="Gates" columns={GATE_COLUMNS} rows={GATES} rowKey={(g) => g.gate} />);
    const qa = screen.getByRole("row", { name: /QA/ });
    const dash = within(qa).getByText("—");
    expect(dash.className).toContain("text-ink-faint");
    expect(
      within(screen.getByRole("row", { name: /Integration/ })).getByText("12m 4s"),
    ).toBeTruthy();
  });

  it("hides its columns at the widths the table asks for", () => {
    const { container, unmount } = render(
      <DataTable label="Gates" columns={GATE_COLUMNS} rows={GATES} rowKey={(g) => g.gate} />,
    );
    const lowCell = () => container.querySelector("th:last-child") as HTMLElement;
    expect(lowCell().className).toContain("@min-[48rem]:table-cell");
    unmount();
    const narrow = render(
      <DataTable
        label="Gates"
        columns={GATE_COLUMNS}
        rows={GATES}
        rowKey={(g) => g.gate}
        hideBelow={{ low: "24rem" }}
      />,
    );
    const header = narrow.container.querySelector("th:last-child") as HTMLElement;
    expect(header.className).toContain("@min-[24rem]:table-cell");
    expect(header.className).not.toContain("@min-[48rem]");
  });
});

describe("InlineWarning", () => {
  it("is one line with the warning icon in the warning color, its text in ink", () => {
    render(<InlineWarning>It changed after the checks</InlineWarning>);
    const line = screen.getByText("It changed after the checks");
    const icon = line.parentElement?.querySelector("svg") as SVGElement;
    expect(icon.getAttribute("aria-hidden")).toBe("true");
    expect(icon.getAttribute("class")).toContain("text-status-warning");
    expect(line.parentElement?.className).toContain("text-body-sm");
    expect(line.parentElement?.className).not.toContain("text-status-warning");
  });

  it("is smaller at the small size, for a hint under a sentence", () => {
    render(<InlineWarning size="sm">1 of 2 changed after the checks</InlineWarning>);
    const line = screen.getByText("1 of 2 changed after the checks").parentElement as HTMLElement;
    expect(line.className).toContain("text-label");
    expect(line.querySelector("svg")?.getAttribute("width")).toBe("14");
  });
});
