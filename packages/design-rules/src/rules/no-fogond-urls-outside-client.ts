import { type Rule, stripComments, type Violation } from "../scan.ts";

/** A string that starts a `fogond` API path: a quote or backtick, then `/v1/`. */
const FOGOND_PATH = /["'`]\/v1\//;

/** Rule 7: only `packages/fogond-client` builds `fogond` URLs (CISO N3: every segment is encoded in one place). */
export const noFogondUrlsOutsideClient: Rule = {
  name: "no-fogond-urls-outside-client",
  check(files) {
    const violations: Violation[] = [];
    for (const file of files) {
      if (file.path.startsWith("packages/fogond-client/")) {
        continue;
      }
      stripComments(file.text)
        .split("\n")
        .forEach((text, index) => {
          if (FOGOND_PATH.test(text)) {
            violations.push({
              rule: "no-fogond-urls-outside-client",
              path: file.path,
              line: index + 1,
              message:
                'A "/v1/" path string found outside packages/fogond-client: build the path with buildPath from @fogon/fogond-client, which encodes every segment.',
            });
          }
        });
    }
    return violations;
  },
};
