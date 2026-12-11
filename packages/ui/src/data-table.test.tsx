import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { DataTable, type DataTableColumn } from "./index.ts";

interface Run {
  id: string;
  issue: string;
  station: string;
  tokens: number | null;
}

const RUNS: Run[] = [
  { id: "41", issue: "FOGO-2", station: "Developer", tokens: 99_400 },
  { id: "40", issue: "FOGO-3", station: "CISO", tokens: 1_200 },
  { id: "39", issue: "FOGO-1", station: "Architect", tokens: null },
];

const COLUMNS: DataTableColumn<Run>[] = [
  {
    key: "issue",
    header: "Issue",
    cell: (run) => run.issue,
    grow: true,
    sortValue: (run) => run.issue,
  },
  { key: "station", header: "Station", cell: (run) => run.station, priority: "medium" },
  {
    key: "tokens",
    header: "Tokens",
    cell: (run) => run.tokens ?? "",
    align: "end",
    priority: "low",
    sortValue: (run) => run.tokens,
  },
];

function column(name: string) {
  const headers = screen.getAllByRole("columnheader");
  const index = headers.findIndex((header) => header.textContent === name);
  return screen
    .getAllByRole("row")
    .slice(1)
    .map((row) => within(row).getAllByRole("cell")[index]?.textContent);
}

describe("DataTable", () => {
  it("is a real table, named, with its column headers and a row per item", () => {
    render(<DataTable label="Runs" columns={COLUMNS} rows={RUNS} rowKey={(run) => run.id} />);
    const table = screen.getByRole("table", { name: "Runs" });
    expect(
      within(table)
        .getAllByRole("columnheader")
        .map((header) => header.textContent),
    ).toEqual(["Issue", "Station", "Tokens"]);
    expect(within(table).getAllByRole("row")).toHaveLength(4);
    expect(column("Issue")).toEqual(["FOGO-2", "FOGO-3", "FOGO-1"]);
  });

  it("aligns numbers to the right with tabular figures", () => {
    render(<DataTable label="Runs" columns={COLUMNS} rows={RUNS} rowKey={(run) => run.id} />);
    const cell = screen.getByText("1200").closest("td") as HTMLElement;
    expect(cell.className).toContain("text-right");
    expect(cell.className).toContain("tabular-nums");
    const header = screen.getByRole("columnheader", { name: "Tokens" });
    expect(header.className).toContain("text-right");
  });

  it("sorts by a sortable column, ascending then descending, empty values last", async () => {
    const user = userEvent.setup();
    render(<DataTable label="Runs" columns={COLUMNS} rows={RUNS} rowKey={(run) => run.id} />);
    const header = screen.getByRole("columnheader", { name: "Tokens" });
    expect(header.getAttribute("aria-sort")).toBe("none");
    expect(
      within(screen.getByRole("columnheader", { name: "Station" })).queryByRole("button"),
    ).toBeNull();

    await user.click(within(header).getByRole("button", { name: "Tokens" }));
    // Numbers sort largest first on the first click.
    expect(header.getAttribute("aria-sort")).toBe("descending");
    expect(column("Tokens")).toEqual(["99400", "1200", ""]);

    await user.click(within(header).getByRole("button", { name: "Tokens" }));
    expect(header.getAttribute("aria-sort")).toBe("ascending");
    expect(column("Tokens")).toEqual(["1200", "99400", ""]);

    await user.click(screen.getByRole("button", { name: "Issue" }));
    expect(header.getAttribute("aria-sort")).toBe("none");
    expect(screen.getByRole("columnheader", { name: "Issue" }).getAttribute("aria-sort")).toBe(
      "ascending",
    );
    expect(column("Issue")).toEqual(["FOGO-1", "FOGO-2", "FOGO-3"]);
  });

  it("reports the sort when it is controlled", async () => {
    const user = userEvent.setup();
    const onSortChange = vi.fn();
    render(
      <DataTable
        label="Runs"
        columns={COLUMNS}
        rows={RUNS}
        rowKey={(run) => run.id}
        sort={{ key: "issue", direction: "descending" }}
        onSortChange={onSortChange}
      />,
    );
    expect(column("Issue")).toEqual(["FOGO-3", "FOGO-2", "FOGO-1"]);
    await user.click(screen.getByRole("button", { name: "Issue" }));
    expect(onSortChange).toHaveBeenCalledWith({ key: "issue", direction: "ascending" });
  });

  it("links each row from its first column, the selected one marked current", () => {
    render(
      <DataTable
        label="Runs"
        columns={COLUMNS}
        rows={RUNS}
        rowKey={(run) => run.id}
        rowHref={(run) => `/activity?run=${run.id}`}
        selectedKey="40"
      />,
    );
    const links = screen.getAllByRole("link");
    expect(links.map((link) => link.getAttribute("href"))).toEqual([
      "/activity?run=41",
      "/activity?run=40",
      "/activity?run=39",
    ]);
    expect(links[0]?.textContent).toBe("FOGO-2");
    expect(links[1]?.getAttribute("aria-current")).toBe("true");
  });

  it("hides the low-priority columns when its container is narrow", () => {
    render(<DataTable label="Runs" columns={COLUMNS} rows={RUNS} rowKey={(run) => run.id} />);
    const station = screen.getByRole("columnheader", { name: "Station" });
    const tokens = screen.getByRole("columnheader", { name: "Tokens" });
    expect(station.className).toContain("hidden");
    expect(station.className).toContain("@min-[36rem]:table-cell");
    expect(tokens.className).toContain("@min-[48rem]:table-cell");
    expect(screen.getByRole("columnheader", { name: "Issue" }).className).not.toContain("hidden");
  });

  it("shows its empty state in place of the rows", () => {
    render(
      <DataTable
        label="Runs"
        columns={COLUMNS}
        rows={[]}
        rowKey={(run) => run.id}
        empty="No runs in these dates"
      />,
    );
    const cell = screen.getByText("No runs in these dates").closest("td") as HTMLTableCellElement;
    expect(cell.colSpan).toBe(3);
  });

  it("holds the shape of its rows while loading", () => {
    render(<DataTable label="Runs" columns={COLUMNS} rows={[]} rowKey={(run) => run.id} loading />);
    const table = screen.getByRole("table", { name: "Runs" });
    expect(table.getAttribute("aria-busy")).toBe("true");
    expect(within(table).getAllByRole("row")).toHaveLength(6);
  });
});

describe("DataTable on a card", () => {
  it("draws its own flat card, header strip and title inside it, the header on the card's color", () => {
    render(
      <DataTable
        label="Runs"
        title="Per role"
        surface="card"
        columns={[{ key: "name", header: "Name", cell: (row: { name: string }) => row.name }]}
        rows={[{ name: "Developer" }]}
        rowKey={(row) => row.name}
      />,
    );
    const table = screen.getByRole("table", { name: "Runs" });
    const card = table.closest("[data-table-surface]") as HTMLElement;
    expect(card.dataset.tableSurface).toBe("card");
    expect(card.className).toContain("rounded-card");
    expect(card.className).toContain("bg-surface-card");
    expect(card.textContent).toContain("Per role");
    // A sticky header keeps the surface it sits on, not the page's.
    const header = screen.getByRole("columnheader", { name: "Name" });
    expect(header.className).toContain("bg-surface-card");
    expect(header.className).not.toContain("bg-surface-background");
  });
});

describe("DataTable rowHighlightKey", () => {
  it("marks a row whose key changed between renders", () => {
    const table = (runs: Run[]) => (
      <DataTable
        label="Runs"
        columns={COLUMNS}
        rows={runs}
        rowKey={(run) => run.id}
        rowHighlightKey={(run) => run.station}
      />
    );
    const { rerender } = render(table(RUNS));
    const rows = () => within(screen.getByRole("table")).getAllByRole("row").slice(1);
    expect(rows().some((r) => r.hasAttribute("data-changed"))).toBe(false);
    const [first, ...rest] = RUNS as [Run, ...Run[]];
    rerender(table([{ ...first, station: "qa" }, ...rest]));
    const [changed, ...others] = rows();
    expect(changed?.getAttribute("data-changed")).toBe("1");
    expect(changed?.className).toContain("fogon-row-changed");
    expect(others.some((r) => r.hasAttribute("data-changed"))).toBe(false);
  });
});
