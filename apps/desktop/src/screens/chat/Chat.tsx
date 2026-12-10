import { Ember } from "@fogon/brand";
import { buildPath, cacheEffects, type components, FogondError, keys } from "@fogon/fogond-client";
import {
  Button,
  EmptyState,
  Monogram,
  Notice,
  Page,
  PageHeader,
  Skeleton,
  StationAvatar,
} from "@fogon/ui";
import { useInfiniteQuery, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { Link, useParams } from "react-router";
import { useConnectionState, useFogond } from "../../app/connection.tsx";
import { applyEffect } from "../../app/events.tsx";
import { SyncDialog } from "../../app/ProjectSync.tsx";
import { useProjects } from "../../app/projects.tsx";
import { Composer } from "./Composer.tsx";
import { FILL } from "./layout.ts";
import { type ChatMessage, DaySeparator, MessageView } from "./MessageView.tsx";
import { threadRows } from "./thread.ts";

type ChatSession = components["schemas"]["ChatSession"];
type MessagesPage = { messages: ChatMessage[]; next_cursor: string | null };

/** How many session messages one page asks for. */
const PAGE_LIMIT = 50;

/** How close to the top (px) the thread loads the next older page. */
const TOP_EDGE = 48;

/** How close to the bottom (px) the thread still follows new messages. */
const BOTTOM_EDGE = 120;

/** A request body of `POST /v1/chat/{project}/messages` (`text` alone, or with the card answer fields). */
type SendBody = { text: string; in_reply_to?: string; choice?: string };

function codeOf(error: unknown): string {
  return error instanceof FogondError ? error.code : "unknown";
}

/** What went wrong, in the words of the contract's errors for the chat routes. */
function ErrorNotice({
  error,
  refused,
  onRetry,
}: {
  error: unknown;
  refused: string | null | undefined;
  onRetry?: () => void;
}) {
  const retry =
    onRetry === undefined ? undefined : (
      <Button size="sm" onClick={onRetry}>
        Try again
      </Button>
    );
  switch (codeOf(error)) {
    case "setup_required":
      return (
        <Notice
          title="Fogón is not set up yet"
          action={
            <Button asChild size="sm">
              <Link to="/welcome">Go to setup</Link>
            </Button>
          }
        >
          The chat opens once the kitchen is set up.
        </Notice>
      );
    case "not_allowed":
      return (
        <Notice title="The chat is not available">
          {refused ?? "This project has no Chief of Staff the chat can talk to yet."}
        </Notice>
      );
    case "orchestrator_unavailable":
      return (
        <Notice title="Multica did not answer" action={retry}>
          Fogón could not reach Multica. Nothing was lost; try again in a moment.
        </Notice>
      );
    case "not_found":
      return <Notice title="Fogón does not know this project">Check the project name.</Notice>;
    default:
      return (
        <Notice title="The chat failed" action={retry}>
          Something went wrong talking to the daemon ({codeOf(error)}).
        </Notice>
      );
  }
}

/** The Chief of Staff chat of one project (D57): the app's main path. */
export function Chat() {
  const { project = "" } = useParams();
  const client = useFogond();
  const queryClient = useQueryClient();
  const connection = useConnectionState();
  // Nothing is asked before the health check passes, and never in setup mode (the shell sends the human to setup).
  const ready = connection.kind === "connected" && !connection.setupMode;
  const refused = client.health()?.chat?.refused;
  // A project the daemon lists without a chat (not synced yet) says so, instead of asking for a chat it has not.
  const projects = useProjects();
  const entry = projects.data?.projects.find((candidate) => candidate.name === project);
  const notSynced = entry !== undefined && !entry.chat;
  const [syncing, setSyncing] = useState(false);

  const session = useQuery({
    queryKey: keys.chat(project),
    queryFn: () => client.get<ChatSession>(buildPath(["chat", project])),
    enabled: ready && !projects.isPending && !notSynced,
  });

  const history = useInfiniteQuery({
    queryKey: keys.chatMessages(project),
    queryFn: ({ pageParam }) =>
      client.get<MessagesPage>(
        buildPath(["chat", project, "messages"], { cursor: pageParam, limit: PAGE_LIMIT }),
      ),
    initialPageParam: undefined as string | undefined,
    getNextPageParam: (last) => last.next_cursor ?? undefined,
    enabled: session.isSuccess,
  });

  // A cursor the daemon no longer keeps (400 invalid_query): start again from the newest page.
  const { isFetchNextPageError, error: historyError } = history;
  useEffect(() => {
    if (isFetchNextPageError && codeOf(historyError) === "invalid_query") {
      void queryClient.resetQueries({ queryKey: keys.chatMessages(project) });
    }
  }, [isFetchNextPageError, historyError, queryClient, project]);

  const start = useMutation({
    mutationFn: () => client.post<ChatSession>(buildPath(["chat", project, "session"]), {}),
    onSuccess: (created) => queryClient.setQueryData(keys.chat(project), created),
  });

  // One Idempotency-Key per user action: a retry of the same body reuses it.
  const pending = useRef<{ body: string; key: string } | null>(null);
  const send = useMutation({
    mutationFn: (body: SendBody) => {
      const serialized = JSON.stringify(body);
      if (pending.current?.body !== serialized) {
        pending.current = { body: serialized, key: crypto.randomUUID() };
      }
      return client.post<ChatMessage>(buildPath(["chat", project, "messages"]), body, {
        idempotencyKey: pending.current.key,
      });
    },
    onSuccess: (message) => {
      pending.current = null;
      const event = { id: "local", type: "chat.message", data: { project, message } } as const;
      // The same upsert the event stream applies, so the reply's echo and the event never double.
      for (const effect of cacheEffects(event)) {
        applyEffect(queryClient, effect);
      }
    },
  });
  const sendMessage = useCallback(
    async (body: SendBody): Promise<boolean> => {
      try {
        await send.mutateAsync(body);
        return true;
      } catch {
        return false;
      }
    },
    [send.mutateAsync],
  );

  const messages = (history.data?.pages ?? []).toReversed().flatMap((page) => page.messages);
  const newestChief = messages.findLast(
    (m) => m.author === "chief_of_staff" && m.source === "chat",
  );
  const chips = newestChief?.quick_actions ?? [];

  const thinking = session.data?.cos_state === "thinking" || send.isPending;

  // Keep the position: follow new messages at the bottom, and hold the view when older ones load above. The thread
  // scrolls with the page, so the scroller is the page's body.
  const page = useRef<HTMLElement>(null);
  const scroller = () => page.current?.querySelector<HTMLElement>("[data-page-body]") ?? null;
  const edge = useRef<{ height: number; atBottom: boolean }>({ height: 0, atBottom: true });
  const count = messages.length;
  const first = messages[0]?.id;
  // biome-ignore lint/correctness/useExhaustiveDependencies: runs when the thread's content changes
  useLayoutEffect(() => {
    const el = scroller();
    if (el === null) {
      return;
    }
    if (edge.current.atBottom) {
      el.scrollTop = el.scrollHeight;
    } else {
      el.scrollTop += el.scrollHeight - edge.current.height;
    }
    edge.current.height = el.scrollHeight;
  }, [count, first, thinking]);

  const { hasNextPage, isFetchingNextPage, fetchNextPage } = history;
  const onScroll = (event: React.UIEvent) => {
    const el = scroller();
    if (el === null || event.target !== el) {
      return;
    }
    edge.current.height = el.scrollHeight;
    edge.current.atBottom = el.scrollHeight - el.scrollTop - el.clientHeight < BOTTOM_EDGE;
    if (el.scrollTop < TOP_EDGE && hasNextPage && !isFetchingNextPage) {
      void fetchNextPage();
    }
  };

  // An answer names the message of its card and the option: fogond writes the header the Chief of
  // Staff reads (`reply_to`, `choice`) and, for a note on an issue, comments in that issue. It is
  // never a `steer`. The card's own `answer` comes with the thread, so it is read again.
  const answerOf = (message: ChatMessage) => (choice: string, text: string) => {
    void sendMessage({ text, in_reply_to: message.id, choice }).then((sent) => {
      if (sent) {
        void queryClient.invalidateQueries({ queryKey: keys.chatMessages(project) });
      }
    });
  };

  const noSession = session.isSuccess && session.data.session === null;

  let body: React.ReactNode;
  if (notSynced) {
    body = (
      <>
        <EmptyState
          variant="page"
          media={<Ember state="idle" station="chief-of-staff" size={72} />}
          title={`${project} is not synced to Multica yet`}
          description="Its chat opens once the sync has created the project and its Chief of Staff in Multica."
          action={<Button onClick={() => setSyncing(true)}>Review the sync</Button>}
        />
        <SyncDialog open={syncing} onOpenChange={setSyncing} />
      </>
    );
  } else if (session.isError) {
    body = (
      <ErrorNotice error={session.error} refused={refused} onRetry={() => void session.refetch()} />
    );
  } else if (session.isPending) {
    body = <ThreadSkeleton />;
  } else if (noSession) {
    body = (
      <EmptyState
        variant="page"
        media={<Ember state="idle" station="chief-of-staff" size={72} />}
        title="No conversation yet"
        description="Start it to talk with this project's Chief of Staff."
        action={
          <div className="flex flex-col items-center gap-4">
            <Button variant="primary" disabled={start.isPending} onClick={() => start.mutate()}>
              Start the conversation
            </Button>
            {start.isError ? <ErrorNotice error={start.error} refused={refused} /> : null}
          </div>
        }
      />
    );
  } else {
    const empty = history.isSuccess && messages.length === 0;
    body = (
      // The column runs to the page's bottom edge, where the composer stays pinned while the thread scrolls.
      <div className="-mb-12 flex min-w-0 flex-1 flex-col">
        <div className="flex min-w-0 flex-1 flex-col">
          {hasNextPage ? (
            <div className="flex justify-center pb-2">
              <Button
                size="sm"
                variant="ghost"
                disabled={isFetchingNextPage}
                onClick={() => void fetchNextPage()}
              >
                {isFetchingNextPage ? "Loading…" : "Load older messages"}
              </Button>
            </div>
          ) : null}
          {history.isError && !isFetchNextPageError ? (
            <ErrorNotice
              error={history.error}
              refused={refused}
              onRetry={() => void history.refetch()}
            />
          ) : null}
          {history.isPending && !history.isError ? <ThreadSkeleton /> : null}
          {empty ? (
            <EmptyState
              variant="page"
              media={<StationAvatar station="chief-of-staff" size="xl" />}
              title="Say hello to your Chief of Staff"
              description="Ask for a change, a status, or a decision."
            />
          ) : null}
          <ol className="flex min-w-0 flex-col pb-6" aria-label="Conversation">
            {threadRows(messages).map((row) =>
              row.kind === "day" ? (
                <DaySeparator key={row.key} label={row.label} />
              ) : (
                <MessageView
                  key={row.message.id}
                  message={row.message}
                  first={row.first}
                  onAnswer={answerOf}
                  disabled={send.isPending}
                />
              ),
            )}
          </ol>
          {thinking ? (
            <p
              role="status"
              className="grid grid-cols-[2rem_minmax(0,1fr)] items-center gap-x-3 pb-6 text-body-sm text-ink-muted"
            >
              <span className="flex justify-center">
                <Ember
                  state="working"
                  station="chief-of-staff"
                  size={32}
                  label="Chief of Staff working"
                />
              </span>
              Chief of Staff is thinking…
            </p>
          ) : null}
        </div>
        <div className="sticky bottom-0 z-(--fogon-z-sticky) flex flex-col gap-2 bg-surface-background pb-(--fogon-page-gutter) before:pointer-events-none before:absolute before:inset-x-0 before:-top-6 before:h-6 before:bg-linear-to-t before:from-surface-background before:to-transparent">
          {send.isError ? <ErrorNotice error={send.error} refused={refused} /> : null}
          {chips.length > 0 ? (
            <ul className="flex flex-wrap gap-2" aria-label="Quick replies">
              {chips.map((chip) => (
                <li key={chip.label}>
                  <Button
                    size="sm"
                    disabled={send.isPending}
                    onClick={() => void sendMessage({ text: chip.label })}
                  >
                    {chip.label}
                  </Button>
                </li>
              ))}
            </ul>
          ) : null}
          <Composer
            busy={send.isPending}
            disabled={false}
            onSend={(text) => sendMessage({ text })}
          />
        </div>
      </div>
    );
  }

  return (
    <Page
      ref={page}
      width="reading"
      onScrollCapture={onScroll}
      className={FILL}
      header={
        <PageHeader
          sticky
          leading={
            <StationAvatar
              station="chief-of-staff"
              size="xl"
              {...(thinking ? { status: "cooking" as const } : {})}
            />
          }
          title="Chief of Staff"
          description={
            <span className="inline-flex max-w-full min-w-0 items-center gap-1.5 align-middle">
              <Monogram name={project} size="xs" />
              <span className="truncate">{project}</span>
            </span>
          }
        />
      }
    >
      {body}
    </Page>
  );
}

/** The thread's shape while it loads: two runs and an answer, no spinner. */
function ThreadSkeleton() {
  return (
    <div aria-busy className="flex flex-col gap-6">
      {[0, 1].map((run) => (
        <div key={run} className="grid grid-cols-[2rem_minmax(0,1fr)] gap-x-3">
          <Skeleton className="size-8 rounded-full" />
          <div className="flex flex-col gap-2 pt-1">
            <Skeleton className="h-4 w-32" />
            <Skeleton className="h-4 w-full" />
            <Skeleton className="h-4 w-3/4" />
          </div>
        </div>
      ))}
      <Skeleton className="ml-auto h-10 w-1/2 rounded-card" />
    </div>
  );
}
