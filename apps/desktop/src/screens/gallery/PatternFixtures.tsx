import {
  Button,
  CodeBlock,
  EmptyState,
  KeyValue,
  OutsideLink,
  Page,
  PageHeader,
  SidePanel,
  Skeleton,
  StatusBadge,
  Textarea,
} from "@fogon/ui";
import type { ReactNode } from "react";
import { openOutside } from "../../app/links.tsx";
import type { FixtureContext } from "./DataFixtures.tsx";

const CONFIG = JSON.stringify(
  {
    model: "claude-opus",
    permissions: { allow: ["Bash(pnpm test:*)", "Bash(cargo test:*)"], deny: ["Bash(git push:*)"] },
    env: {},
  },
  null,
  2,
);

/**
 * The pieces the screens built first and the system took in: links, page slots, code, panels and the smaller
 * patterns of the chat, the line, the pass and the welcome. One entry per component, with its variants.
 */
export const PATTERN_FIXTURES: Record<string, (context: FixtureContext) => ReactNode> = {
  "page-footer": () => (
    <div className="flex flex-col gap-4">
      <div className="h-80 overflow-hidden rounded-card border border-surface-border bg-surface-background">
        <Page
          as="div"
          width="reading"
          fill
          footerEdge="fade"
          footer={
            <Textarea aria-label="Message" placeholder="Message the Chief of Staff" rows={2} />
          }
          header={<PageHeader sticky title="Chief of Staff" />}
        >
          <div className="flex flex-col gap-3">
            {[0, 1, 2, 3].map((line) => (
              <Skeleton key={line} className="h-10 w-full" />
            ))}
          </div>
        </Page>
      </div>
      <div className="h-80 overflow-hidden rounded-card border border-surface-border bg-surface-background">
        <Page
          as="div"
          header={<PageHeader title="The pass" />}
          footer={
            <div className="flex flex-wrap items-center gap-x-4 gap-y-3">
              <p className="min-w-0 flex-1 text-body-sm text-ink-foreground">
                Merges 2 pull requests at the heads shown.
              </p>
              <div className="flex shrink-0 gap-2">
                <Button>Send back</Button>
                <Button variant="primary">Merge</Button>
              </div>
            </div>
          }
        >
          <Skeleton className="h-40 w-full" />
        </Page>
      </div>
    </div>
  ),
  "page-fill": () => (
    <div className="h-72 overflow-hidden rounded-card border border-surface-border bg-surface-background">
      <Page as="div" width="reading" fill>
        <EmptyState
          variant="page"
          title="No projects yet"
          description="Open a folder with your project's git clone."
          action={<Button variant="primary">Open a folder…</Button>}
        />
      </Page>
    </div>
  ),
  "code-block": () => (
    <div className="flex max-w-2xl flex-col gap-4">
      <CodeBlock code={CONFIG} height="bounded" copy copyLabel="Copy the config" />
      <CodeBlock
        wrap
        code="Run `pnpm --filter desktop e2e` before the pull request; a long line wraps in the chat's column instead of pushing it wider."
      />
    </div>
  ),
  "side-panel": () => (
    <div className="flex h-80 overflow-hidden rounded-card border border-surface-border bg-surface-background">
      <div className="min-w-0 flex-1 p-4 text-body-sm text-ink-muted">
        The list stays usable beside the panel.
      </div>
      <SidePanel
        label="FOGO-2"
        title="Waitlist API"
        description="With the Developer"
        actions={<Button size="sm">Open the pass</Button>}
        onClose={() => {}}
      >
        <KeyValue
          items={[
            {
              label: "Status",
              value: <StatusBadge size="sm" status="cooking" label="In development" />,
            },
            { label: "Branch", value: <span className="font-mono">fogo-2-waitlist-api</span> },
          ]}
        />
      </SidePanel>
    </div>
  ),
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
