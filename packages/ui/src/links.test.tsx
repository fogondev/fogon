import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { Breadcrumb, OutsideLink, type RenderLink, safeHttpsUrl } from "./index.ts";

describe("safeHttpsUrl", () => {
  it("keeps a plain https address and refuses every other one", () => {
    expect(safeHttpsUrl("https://github.com/fogondev/fogon/pull/12")?.host).toBe("github.com");
    for (const target of [
      "http://github.com",
      "javascript:alert(1)",
      "https://user:secret@github.com",
      "file:///etc/passwd",
      "not a url",
    ]) {
      expect(safeHttpsUrl(target), target).toBeNull();
    }
  });
});

describe("OutsideLink", () => {
  it("names its destination host and opens it with the app's opener, not in the app", () => {
    const onOpen = vi.fn();
    render(
      <OutsideLink href="https://github.com/fogondev/fogon/pull/12" onOpen={onOpen}>
        Open on GitHub
      </OutsideLink>,
    );
    const link = screen.getByRole("link", { name: "Open on GitHub (github.com)" });
    expect(link.getAttribute("href")).toBe("https://github.com/fogondev/fogon/pull/12");
    expect(link.getAttribute("rel")).toBe("noopener noreferrer");
    expect(link.querySelector("svg")).not.toBeNull();
    const event = new MouseEvent("click", { bubbles: true, cancelable: true });
    fireEvent(link, event);
    expect(event.defaultPrevented).toBe(true);
    expect(onOpen).toHaveBeenCalledWith("https://github.com/fogondev/fogon/pull/12");
  });

  it("draws nothing for an address that is not plain https", () => {
    const { container } = render(
      <OutsideLink href="http://github.com/fogondev" onOpen={() => {}}>
        Open on GitHub
      </OutsideLink>,
    );
    expect(container.firstChild).toBeNull();
  });
});

describe("RenderLink", () => {
  it("is the one link contract: the breadcrumb takes the same router link as the rows", () => {
    const routerLink: RenderLink = ({ href, className, children }) => (
      <a data-router="" href={`#${href}`} className={className}>
        {children}
      </a>
    );
    render(
      <Breadcrumb
        items={[{ label: "The line", href: "/line" }, { label: "Developer" }]}
        renderLink={routerLink}
      />,
    );
    const link = screen.getByRole("link", { name: "The line" });
    expect(link.getAttribute("href")).toBe("#/line");
    expect(link.hasAttribute("data-router")).toBe(true);
  });
});
