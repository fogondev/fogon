import { Button, EmptyState, OutsideLink, Page, PageHeader, Skeleton, Textarea } from "@fogon/ui";
import type { ReactNode } from "react";
import { openOutside } from "../../app/links.tsx";
import type { FixtureContext } from "./DataFixtures.tsx";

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
