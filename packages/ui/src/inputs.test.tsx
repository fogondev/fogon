import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { Search } from "lucide-react";
import { useState } from "react";
import { describe, expect, it, vi } from "vitest";
import {
  BUTTON_VARIANTS,
  Button,
  type DateRange,
  DateRangePicker,
  Input,
  SearchInput,
  SegmentedControl,
  Select,
} from "./index.ts";

describe("Button, disabled", () => {
  it("keeps readable ink on a neutral fill in every variant, never a faded primary", () => {
    for (const variant of BUTTON_VARIANTS) {
      const { unmount } = render(
        <Button variant={variant} disabled>
          {variant}
        </Button>,
      );
      const button = screen.getByRole("button", { name: variant });
      expect(button.className).not.toContain("disabled:opacity");
      expect(button.className).toContain("disabled:text-ink-faint");
      if (variant !== "ghost") {
        expect(button.className).toContain("disabled:bg-surface-raised");
      }
      unmount();
    }
  });
});

describe("Input, slots", () => {
  it("places a leading icon and a trailing element inside the field and pads the text around them", () => {
    render(
      <Input
        aria-label="Issue"
        leading={<Search aria-hidden size={16} />}
        trailing={<span>⌘K</span>}
      />,
    );
    const input = screen.getByRole("textbox", { name: "Issue" });
    const field = input.parentElement as HTMLElement;
    expect(field.hasAttribute("data-input-field")).toBe(true);
    expect(within(field).getByText("⌘K")).toBeTruthy();
    expect(input.className).toContain("pl-9");
    expect(input.className).toContain("pr-8");
  });

  it("is a bare input without slots", () => {
    render(<Input aria-label="Name" />);
    expect(screen.getByRole("textbox").parentElement?.hasAttribute("data-input-field")).toBe(false);
  });
});

const STATUS_OPTIONS = [
  { value: "all", label: "All" },
  { value: "cooking", label: "Cooking", count: 2 },
  { value: "failed", label: "Failed" },
] as const;

function Segmented({ onValueChange }: { onValueChange?: (value: string) => void }) {
  const [value, setValue] = useState("all");
  return (
    <SegmentedControl
      label="Status"
      value={value}
      onValueChange={(next) => {
        setValue(next);
        onValueChange?.(next);
      }}
      options={STATUS_OPTIONS}
    />
  );
}

describe("SegmentedControl", () => {
  it("is a named radio group with one checked option and its counts", () => {
    render(<Segmented />);
    const group = screen.getByRole("radiogroup", { name: "Status" });
    const radios = within(group).getAllByRole("radio");
    expect(radios.map((radio) => radio.getAttribute("aria-checked"))).toEqual([
      "true",
      "false",
      "false",
    ]);
    expect(within(radios[1] as HTMLElement).getByText("2").className).toContain("tabular-nums");
  });

  it("selects on click and never ends with nothing selected", async () => {
    const user = userEvent.setup();
    const onValueChange = vi.fn();
    render(<Segmented onValueChange={onValueChange} />);
    await user.click(screen.getByRole("radio", { name: /Cooking/ }));
    expect(onValueChange).toHaveBeenLastCalledWith("cooking");
    await user.click(screen.getByRole("radio", { name: /Cooking/ }));
    expect(onValueChange).toHaveBeenCalledTimes(1);
    expect(screen.getByRole("radio", { name: /Cooking/ }).getAttribute("aria-checked")).toBe(
      "true",
    );
  });

  it("moves with the arrow keys and selects with Space", async () => {
    const user = userEvent.setup();
    const onValueChange = vi.fn();
    render(<Segmented onValueChange={onValueChange} />);
    await user.click(screen.getByRole("radio", { name: "All" }));
    await user.keyboard("{ArrowRight}{ArrowRight}");
    expect(document.activeElement).toBe(screen.getByRole("radio", { name: "Failed" }));
    await user.keyboard(" ");
    expect(onValueChange).toHaveBeenLastCalledWith("failed");
  });
});

const STATIONS = [
  { value: "all", label: "All stations" },
  { value: "developer", label: "Developer" },
  { value: "devops", label: "DevOps" },
];

describe("Select", () => {
  it("is a named combobox that shows the placeholder until a value is picked", () => {
    render(
      <Select
        label="Station"
        options={STATIONS}
        placeholder="Any station"
        onValueChange={vi.fn()}
      />,
    );
    const trigger = screen.getByRole("combobox", { name: "Station" });
    expect(trigger.textContent).toContain("Any station");
  });

  it("opens a listbox and picks an option with the pointer", async () => {
    const user = userEvent.setup();
    const onValueChange = vi.fn();
    render(<Select label="Station" options={STATIONS} value="all" onValueChange={onValueChange} />);
    await user.click(screen.getByRole("combobox", { name: "Station" }));
    const listbox = await screen.findByRole("listbox");
    await user.click(within(listbox).getByRole("option", { name: "Developer" }));
    expect(onValueChange).toHaveBeenCalledWith("developer");
  });

  it("opens and picks with the keyboard", async () => {
    const user = userEvent.setup();
    const onValueChange = vi.fn();
    render(<Select label="Station" options={STATIONS} value="all" onValueChange={onValueChange} />);
    screen.getByRole("combobox", { name: "Station" }).focus();
    await user.keyboard("{Enter}");
    await screen.findByRole("listbox");
    await user.keyboard("{ArrowDown}{Enter}");
    expect(onValueChange).toHaveBeenCalledWith("developer");
  });
});

function Search_({
  initial = "",
  onValueChange,
}: {
  initial?: string;
  onValueChange?: (v: string) => void;
}) {
  const [value, setValue] = useState(initial);
  return (
    <SearchInput
      label="Issue"
      placeholder="FOGO-…"
      value={value}
      onValueChange={(next) => {
        setValue(next);
        onValueChange?.(next);
      }}
    />
  );
}

describe("SearchInput", () => {
  it("is a named search box with its placeholder and no clear button while empty", () => {
    render(<Search_ />);
    const box = screen.getByRole("searchbox", { name: "Issue" });
    expect(box.getAttribute("placeholder")).toBe("FOGO-…");
    expect(screen.queryByRole("button", { name: "Clear search" })).toBeNull();
  });

  it("reports what is typed, and the clear button empties it and gives the focus back", async () => {
    const user = userEvent.setup();
    const onValueChange = vi.fn();
    render(<Search_ onValueChange={onValueChange} />);
    const box = screen.getByRole("searchbox", { name: "Issue" });
    await user.type(box, "FOGO-2");
    expect(onValueChange).toHaveBeenLastCalledWith("FOGO-2");
    await user.click(screen.getByRole("button", { name: "Clear search" }));
    expect(onValueChange).toHaveBeenLastCalledWith("");
    expect((box as HTMLInputElement).value).toBe("");
    expect(document.activeElement).toBe(box);
    expect(screen.queryByRole("button", { name: "Clear search" })).toBeNull();
  });

  it("clears with Escape", async () => {
    const user = userEvent.setup();
    const onValueChange = vi.fn();
    render(<Search_ initial="FOGO-9" onValueChange={onValueChange} />);
    screen.getByRole("searchbox", { name: "Issue" }).focus();
    await user.keyboard("{Escape}");
    expect(onValueChange).toHaveBeenLastCalledWith("");
  });
});

const TODAY = "2026-12-10";

function Range({
  initial = { since: null, until: null },
  onChange,
}: {
  initial?: DateRange;
  onChange?: (range: DateRange) => void;
}) {
  const [value, setValue] = useState<DateRange>(initial);
  return (
    <DateRangePicker
      label="Dates"
      today={TODAY}
      value={value}
      onChange={(next) => {
        setValue(next);
        onChange?.(next);
      }}
    />
  );
}

describe("DateRangePicker", () => {
  it("says the range in words on its trigger, or that any date goes", () => {
    const { unmount } = render(<Range />);
    expect(screen.getByRole("button", { name: /Dates/ }).textContent).toContain("Any date");
    unmount();
    render(<Range initial={{ since: "2026-12-03", until: "2026-12-10" }} />);
    expect(screen.getByRole("button", { name: /Dates/ }).textContent).toContain("Dec 3 – Dec 10");
  });

  it("adds the year when the range is not in this year", () => {
    render(<Range initial={{ since: "2025-12-30", until: "2026-01-02" }} />);
    expect(screen.getByRole("button", { name: /Dates/ }).textContent).toContain(
      "Dec 30, 2025 – Jan 2, 2026",
    );
  });

  it("picks a range with two clicks on the month grid, in either order", async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    render(<Range onChange={onChange} />);
    await user.click(screen.getByRole("button", { name: /Dates/ }));
    const grid = await screen.findByRole("grid", { name: "December 2026" });
    await user.click(within(grid).getByRole("button", { name: /December 10, 2026/ }));
    expect(onChange).not.toHaveBeenCalled();
    await user.click(within(grid).getByRole("button", { name: /December 3, 2026/ }));
    expect(onChange).toHaveBeenLastCalledWith({ since: "2026-12-03", until: "2026-12-10" });
    expect(screen.queryByRole("grid")).toBeNull();
  });

  it("offers presets that end today", async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    render(<Range onChange={onChange} />);
    await user.click(screen.getByRole("button", { name: /Dates/ }));
    await user.click(await screen.findByRole("button", { name: "Last 7 days" }));
    expect(onChange).toHaveBeenLastCalledWith({ since: "2026-12-04", until: "2026-12-10" });
    await user.click(screen.getByRole("button", { name: /Dates/ }));
    await user.click(await screen.findByRole("button", { name: "Last 30 days" }));
    expect(onChange).toHaveBeenLastCalledWith({ since: "2026-11-11", until: "2026-12-10" });
  });

  it('names "Any date" once when nothing is picked: the shortcut, not the footer too', async () => {
    const user = userEvent.setup();
    render(<Range />);
    await user.click(screen.getByRole("button", { name: /Dates/ }));
    const picker = await screen.findByRole("dialog", { name: "Dates" });
    expect(within(picker).getAllByText("Any date")).toHaveLength(1);
    expect(within(picker).getByText("Pick the first day")).toBeTruthy();
  });

  it("clears the range", async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    render(<Range initial={{ since: "2026-12-03", until: "2026-12-10" }} onChange={onChange} />);
    await user.click(screen.getByRole("button", { name: /Dates/ }));
    await user.click(await screen.findByRole("button", { name: "Any date" }));
    expect(onChange).toHaveBeenLastCalledWith({ since: null, until: null });
  });

  it("moves through the days and months with the keyboard", async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    render(<Range initial={{ since: "2026-12-03", until: "2026-12-10" }} onChange={onChange} />);
    await user.click(screen.getByRole("button", { name: /Dates/ }));
    const grid = await screen.findByRole("grid", { name: "December 2026" });
    // The focus starts on the range's end.
    expect(document.activeElement?.getAttribute("aria-label")).toMatch(/December 10, 2026/);
    await user.keyboard("{ArrowLeft}{ArrowUp}");
    expect(document.activeElement?.getAttribute("aria-label")).toMatch(/December 2, 2026/);
    await user.keyboard("{Enter}{ArrowRight}{Enter}");
    expect(onChange).toHaveBeenLastCalledWith({ since: "2026-12-02", until: "2026-12-03" });
    expect(grid.isConnected).toBe(false);
    await user.click(screen.getByRole("button", { name: /Dates/ }));
    await screen.findByRole("grid", { name: "December 2026" });
    await user.keyboard("{PageUp}");
    expect(screen.getByRole("grid", { name: "November 2026" })).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Next month" }));
    expect(screen.getByRole("grid", { name: "December 2026" })).toBeTruthy();
  });

  it("does not offer days after the latest allowed one", async () => {
    const user = userEvent.setup();
    render(
      <DateRangePicker
        label="Dates"
        today={TODAY}
        max={TODAY}
        value={{ since: null, until: null }}
        onChange={vi.fn()}
      />,
    );
    await user.click(screen.getByRole("button", { name: /Dates/ }));
    const grid = await screen.findByRole("grid", { name: "December 2026" });
    expect(
      (within(grid).getByRole("button", { name: /December 11, 2026/ }) as HTMLButtonElement)
        .disabled,
    ).toBe(true);
  });
});
