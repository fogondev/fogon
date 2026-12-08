// Run after `pnpm --filter desktop build`: `pnpm bundle-size` from the repository root.
import process from "node:process";
import budget from "../bundle-size.budget.json" with { type: "json" };
import { judge, measureDist } from "./bundle-size.ts";

const dist = new URL("../../../apps/desktop/dist/", import.meta.url);
const { ok, lines } = judge(measureDist(dist), budget);
process.stdout.write(`${lines.join("\n")}\n`);
process.exitCode = ok ? 0 : 1;
