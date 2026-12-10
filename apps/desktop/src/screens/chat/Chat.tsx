import { Ember } from "@fogon/brand";
import { buildPath, cacheEffects, type components, FogondError, keys } from "@fogon/fogond-client";
import { Button, EmptyState, Notice, PageTitle, Skeleton } from "@fogon/ui";
import { useInfiniteQuery, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { Link, useParams } from "react-router";
import { useConnectionState, useFogond } from "../../app/connection.tsx";
import { applyEffect } from "../../app/events.tsx";
import { SyncDialog } from "../../app/ProjectSync.tsx";
import { useProjects } from "../../app/projects.tsx";
import { Composer } from "./Composer.tsx";
import { type ChatMessage, MessageView } from "./MessageView.tsx";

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
            <Link to="/welcome" className="text-status-running underline">
              Go to setup
            </Link>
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

  // Keep the position: follow new messages at the bottom, and hold the view when older ones load above.
  const thread = useRef<HTMLDivElement>(null);
  const edge = useRef<{ height: number; atBottom: boolean }>({ height: 0, atBottom: true });
  const count = messages.length;
  const first = messages[0]?.id;
  // biome-ignore lint/correctness/useExhaustiveDependencies: runs when the thread's content changes
  useLayoutEffect(() => {
    const el = thread.current;
    if (el === null) {
      return;
    }
    if (edge.current.atBottom) {
      el.scrollTop = el.scrollHeight;
    } else {
      el.scrollTop += el.scrollHeight - edge.current.height;
    }
    edge.current.height = el.scrollHeight;
  }, [count, first]);

  const { hasNextPage, isFetchingNextPage, fetchNextPage } = history;
  const onScroll = () => {
    const el = thread.current;
    if (el === null) {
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

  const thinking = session.data?.cos_state === "thinking" || send.isPending;
  const noSession = session.isSuccess && session.data.session === null;

  let body: React.ReactNode;
  if (notSynced) {
    body = (
      <div className="p-8">
        <EmptyState
          title={`${project} is not synced to Multica yet`}
          description="Its chat opens once the sync has created the project and its Chief of Staff in Multica."
          action={
            <Button variant="primary" onClick={() => setSyncing(true)}>
              Review the sync
            </Button>
          }
        />
        <SyncDialog open={syncing} onOpenChange={setSyncing} />
      </div>
    );
  } else if (session.isError) {
    body = (
      <div className="p-4">
        <ErrorNotice
          error={session.error}
          refused={refused}
          onRetry={() => void session.refetch()}
        />
      </div>
    );
  } else if (session.isPending) {
    body = (
      <div className="flex flex-col gap-3 p-4" aria-busy>
        <Skeleton className="h-16" />
        <Skeleton className="ml-12 h-10" />
        <Skeleton className="h-20" />
      </div>
    );
  } else if (noSession) {
    body = (
      <div className="p-8">
        <EmptyState
          title="No conversation yet"
          description="Start it to talk with this project's Chief of Staff."
          action={
            <Button variant="primary" disabled={start.isPending} onClick={() => start.mutate()}>
              Start the conversation
            </Button>
          }
        />
        {start.isError ? (
          <div className="mt-4">
            <ErrorNotice error={start.error} refused={refused} />
          </div>
        ) : null}
      </div>
    );
  } else {
    body = (
      <>
        <div ref={thread} onScroll={onScroll} className="min-h-0 flex-1 overflow-y-auto p-4">
          {hasNextPage ? (
            <div className="mb-3 flex justify-center">
              <Button size="sm" disabled={isFetchingNextPage} onClick={() => void fetchNextPage()}>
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
          {history.isPending && !history.isError ? <Skeleton className="h-16" /> : null}
          {history.isSuccess && messages.length === 0 ? (
            <EmptyState
              title="Say hello to your Chief of Staff"
              description="Ask for a change, a status, or a decision."
            />
          ) : null}
          <ol className="flex flex-col gap-3" aria-label="Conversation">
            {messages.map((message) => (
              <MessageView
                key={message.id}
                message={message}
                onAnswer={answerOf}
                disabled={send.isPending}
              />
            ))}
          </ol>
        </div>
        <div className="flex flex-col gap-2 border-t border-surface-border p-4">
          {thinking ? (
            <p role="status" className="flex items-center gap-2 text-body-sm text-ink-muted">
              <Ember
                state="working"
                station="chief-of-staff"
                size={24}
                label="Chief of Staff working"
              />
              Chief of Staff is thinking…
            </p>
          ) : null}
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
      </>
    );
  }

  return (
    <main className="flex h-full min-h-0 flex-col">
      <header className="flex items-center gap-3 border-b border-surface-border px-4 py-3">
        <PageTitle>Chief of Staff</PageTitle>
        <span className="font-mono text-label text-ink-muted">{project}</span>
      </header>
      {body}
    </main>
  );
}
