import { lineAt, type Rule, stripComments, type Violation } from "../scan.ts";

const HEX = /(?<![\w&])#(?:[0-9a-fA-F]{8}|[0-9a-fA-F]{6}|[0-9a-fA-F]{3,4})(?![\w-])/g;
const COLOR_FUNCTION = /(?<![\w-])(?:rgba?|hsla?)\(/g;
// bg-[#fff], border-[rgb(0,0,0)], text-[color:var(--x)]; `text-[...]` is flagged whatever it holds.
const ARBITRARY =
  /(?<![\w-])(?:[\w-]+:)*(?:(?:bg|border|fill|stroke|ring|outline|from|via|to|divide|shadow|decoration|accent|caret)-\[(?:#|rgb|hsl|oklch|color:)[^\]]*\]|text-\[[^\]]*\])/g;

/** Where raw color values belong: the token package, and the brand's own SVG assets. */
function allowed(path: string): boolean {
  return path.startsWith("packages/ui-tokens/") || path.startsWith("packages/brand/src/assets/");
}

/** Rule 4: colors come from the token utilities (`bg-surface`, `text-muted`), never from a value in the source. */
export const noArbitraryColors: Rule = {
  name: "no-arbitrary-colors",
  check(files) {
    const violations: Violation[] = [];
    for (const file of files) {
      if (allowed(file.path)) {
        continue;
      }
      const text = stripComments(file.text);
      for (const pattern of [HEX, COLOR_FUNCTION, ARBITRARY]) {
        for (const match of text.matchAll(pattern)) {
          violations.push({
            rule: "no-arbitrary-colors",
            path: file.path,
            line: lineAt(text, match.index),
            message: `Color value "${match[0]}": use a token utility (bg-surface, text-muted, ...) or a var(--color-...) from ui-tokens.`,
          });
        }
      }
    }
    return violations;
  },
};
