import { describe, expect, it } from "vitest";
import { readSourceTree } from "../scan.ts";
import { ALLOWED_RAW_ANCHORS, noRawAnchors } from "./no-raw-anchors.ts";

describe("no-raw-anchors", () => {
  it("holds over the repository's source", () => {
    expect(noRawAnchors.check(readSourceTree())).toEqual([]);
  });

  it("fails a fixture that breaks it, and the message names the fix", () => {
    for (const text of [
      '<a href="https://github.com/fogondev/fogon">GitHub</a>',
      '<a href={passHref(key)} className="underline">Open</a>',
    ]) {
      const violations = noRawAnchors.check([
        { path: "apps/desktop/src/screens/pass/Pass.tsx", text },
      ]);
      expect(violations.length, text).toBe(1);
      expect(violations[0]?.message).toContain("routerLink");
      expect(violations[0]?.message).toContain("OutsideLink");
      expect(violations[0]?.line).toBe(1);
    }
  });

  it("accepts the shared components' plain link and the allowed forms", () => {
    expect(
      noRawAnchors.check([
        { path: "packages/ui/src/lib/link.tsx", text: "<a href={href} className={className} />" },
        {
          path: "apps/desktop/src/a.tsx",
          text: '// a raw <a> is not used\n<OutsideLink href={url} onOpen={openOutside}>Open on GitHub</OutsideLink>\n<Abbr title="x" />',
        },
      ]),
    ).toEqual([]);
  });

  it("allows only listed files, each with a reason", () => {
    for (const [path, reason] of Object.entries(ALLOWED_RAW_ANCHORS)) {
      expect(reason.length, path).toBeGreaterThan(20);
      expect(noRawAnchors.check([{ path, text: "<a href={url.href}>x</a>" }])).toEqual([]);
    }
  });
});
