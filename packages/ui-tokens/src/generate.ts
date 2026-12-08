// Writes src/generated/tokens.css from design/tokens.json and src/light.json.
// Run: `node src/generate.ts` from packages/ui-tokens (node 22.18+ strips the types).
import { mkdirSync, writeFileSync } from "node:fs";
import tokens from "../../../design/tokens.json" with { type: "json" };
import { generateTokensCss, type Tokens } from "./css.ts";
import light from "./light.json" with { type: "json" };

mkdirSync(new URL("./generated/", import.meta.url), { recursive: true });
writeFileSync(
  new URL("./generated/tokens.css", import.meta.url),
  generateTokensCss(tokens as unknown as Tokens, light),
);
