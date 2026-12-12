// @vitest-environment jsdom

import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Checkbox } from "./checkbox.tsx";

afterEach(cleanup);

describe("Checkbox", () => {
  it("is named by its label and reports the new state when the label is clicked", () => {
    const onCheckedChange = vi.fn();
    render(<Checkbox label="mac-mini" checked={false} onCheckedChange={onCheckedChange} />);
    fireEvent.click(screen.getByText("mac-mini"));
    expect(onCheckedChange).toHaveBeenCalledWith(true);
    expect(screen.getByRole("checkbox", { name: /mac-mini/ })).toBeTruthy();
  });

  it("describes itself with the line under the label", () => {
    render(<Checkbox label="vps" description="Online" defaultChecked />);
    const box = screen.getByRole("checkbox", { name: /vps/ });
    expect(box.getAttribute("aria-describedby")).toBeTruthy();
    expect(screen.getByText("Online").id).toBe(box.getAttribute("aria-describedby"));
  });

  it("does not report a change while disabled", () => {
    const onCheckedChange = vi.fn();
    render(<Checkbox label="gone" disabled onCheckedChange={onCheckedChange} />);
    fireEvent.click(screen.getByText("gone"));
    expect(onCheckedChange).not.toHaveBeenCalled();
  });
});
