import { OutsideLink } from "@fogon/ui";
import type { ReactNode } from "react";
import { openOutside } from "../../app/links.tsx";
import type { FixtureContext } from "./DataFixtures.tsx";

/**
 * The pieces the screens built first and the system took in: links, page slots, code, panels and the smaller
 * patterns of the chat, the line, the pass and the welcome. One entry per component, with its variants.
 */
export const PATTERN_FIXTURES: Record<string, (context: FixtureContext) => ReactNode> = {
  "outside-link": () => (
    <div className="flex flex-col items-start gap-2">
      <OutsideLink href="https://github.com/fogondev/fogon/pull/12" onOpen={openOutside}>
        Open on GitHub
      </OutsideLink>
      <OutsideLink href="https://fogon.dev/devlog" onOpen={openOutside}>
        Read the devlog
      </OutsideLink>
    </div>
  ),
};
