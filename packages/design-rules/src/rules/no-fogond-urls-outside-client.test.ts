import { describe, expect, it } from "vitest";
import { readSourceTree } from "../scan.ts";
import { noFogondUrlsOutsideClient } from "./no-fogond-urls-outside-client.ts";

describe("no-fogond-urls-outside-client", () => {
  it("holds over the repository's source", () => {
    expect(noFogondUrlsOutsideClient.check(readSourceTree())).toEqual([]);
  });

  it("fails a fixture that breaks it, and the message names the fix", () => {
    for (const text of [
      'fetch("/v1/issues/" + key)',
      "const p = `/v1/issues/` + key;",
      "const p = '/v1/service';",
    ]) {
      const violations = noFogondUrlsOutsideClient.check([
        { path: "apps/desktop/src/screens/pass/Pass.tsx", text },
      ]);
      expect(violations.length, text).toBe(1);
      expect(violations[0]?.message).toContain("buildPath");
      expect(violations[0]?.line).toBe(1);
    }
  });

  it("accepts the client package and comments", () => {
    expect(
      noFogondUrlsOutsideClient.check([
        { path: "packages/fogond-client/src/paths.ts", text: 'const p = "/v1/x";' },
        { path: "apps/desktop/src/a.ts", text: '// "/v1/x" is built by the client\nconst a = 1;' },
      ]),
    ).toEqual([]);
  });
});
