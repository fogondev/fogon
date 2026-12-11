import { Ember } from "@fogon/brand";
import { buildPath, cacheEffects, type components, keys } from "@fogon/fogond-client";
import {
  Button,
  DaySeparator,
  EmptyState,
  Monogram,
  Page,
  PageHeader,
  PerspectiveAvatar,
  PerspectivesRow,
  QuickReply,
  Skeleton,
} from "@fogon/ui";
import { useInfiniteQuery, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { Link, Navigate, useNavigate, useParams } from "react-router";
import { useConnectionState, useFogond } from "../../app/connection.tsx";
import { codeOf, FogondErrorNotice, type FogondErrorWords } from "../../app/errors.tsx";
import { applyEffect } from "../../app/events.tsx";
import { SyncDialog } from "../../app/ProjectSync.tsx";
import { useProjects } from "../../app/projects.tsx";
import { Composer } from "./Composer.tsx";
import { type ChatMessage, MessageView } from "./MessageView.tsx";
import { threadRows } from "./thread.ts";

type ChatList = components["schemas"]["ChatList"];
type ChatEntry = components["schemas"]["Chat"];
type MessagesPage = { messages: ChatMessage[]; next_cursor: string | null };

/** How many session messages one page asks for. */
const PAGE_LIMIT = 50;

/** How close to the top (px) the thread loads the next older page. */
const TOP_EDGE = 48;

/** How close to the bottom (px) the thread still follows new messages. */
const BOTTOM_EDGE = 120;

/** What the chat says when a request fails; `refused` is the daemon's reason the project has no chat. */
function chatErrors(refused: string | null | undefined): FogondErrorWords {
  return {
    what: "The chat",
    setup: "The chat opens",
    codes: {
      not_allowed: {
        title: "The chat is not available",
        body: refused ?? "This project has no agent the chat can talk to yet.",
      },
      not_found: {
        title: "Fogón does not know this chat",
        body: "Check the project name, or open another chat of the project.",
      },
      session_missing: {
        title: "This chat's conversation is gone",
        body: "Multica no longer has its session. Start a new chat.",
      },
    },
  };
}

/** A request body of `POST /v1/chat/{project}/chats/{chat}/messages` (`text` alone, or with the card answer fields). */
type SendBody = { text: string; in_reply_to?: string; choice?: string };

/**
 * One chat of a project's agent (D57, D105). `/chat/:project` opens the project's newest chat, or the first one when it
 * has none; `/chat/:project/:chat` is that chat. A project has several chats and they share its memory.
 */
export function Chat() {
  const { project = "", chat = "" } = useParams();
  const navigate = useNavigate();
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

  const list = useQuery({
    queryKey: keys.chat(project),
    queryFn: () => client.get<ChatList>(buildPath(["chat", project])),
    enabled: ready && !projects.isPending && !notSynced,
  });
  const current: ChatEntry | undefined = list.data?.chats.find((c) => c.id === chat);
  const missing = chat !== "" && list.isSuccess && current === undefined;

  const create = useMutation({
    mutationFn: () => client.post<ChatEntry>(buildPath(["chat", project, "chats"]), {}),
    onSuccess: (created) => {
      void queryClient.invalidateQueries({ queryKey: keys.chat(project) });
      void navigate(`/chat/${encodeURIComponent(project)}/${encodeURIComponent(created.id)}`);
    },
  });
  // `/chat/:project` with no chat yet opens the first one, once.
  // The ref names the project it opened for: the page is reused when only the project changes.
  const opened = useRef<string | null>(null);
  const { mutate: openFirst } = create;
  const wantsFirst = chat === "" && list.isSuccess && list.data.chats.length === 0;
  useEffect(() => {
    if (wantsFirst && opened.current !== project) {
      opened.current = project;
      openFirst();
    }
  }, [wantsFirst, openFirst, project]);

  const history = useInfiniteQuery({
    queryKey: keys.chatMessages(project, chat),
    queryFn: ({ pageParam }) =>
      client.get<MessagesPage>(
        buildPath(["chat", project, "chats", chat, "messages"], {
          cursor: pageParam,
          limit: PAGE_LIMIT,
        }),
      ),
    initialPageParam: undefined as string | undefined,
    getNextPageParam: (last) => last.next_cursor ?? undefined,
    enabled: current !== undefined,
  });

  // A cursor the daemon no longer keeps (400 invalid_query): start again from the newest page.
  const { isFetchNextPageError, error: historyError } = history;
  useEffect(() => {
    if (isFetchNextPageError && codeOf(historyError) === "invalid_query") {
      void queryClient.resetQueries({ queryKey: keys.chatMessages(project, chat) });
    }
  }, [isFetchNextPageError, historyError, queryClient, project, chat]);

  // One Idempotency-Key per user action: a retry of the same body reuses it.
  const pending = useRef<{ body: string; key: string } | null>(null);
  const send = useMutation({
    mutationFn: (body: SendBody) => {
      const serialized = JSON.stringify(body);
      if (pending.current?.body !== serialized) {
        pending.current = { body: serialized, key: crypto.randomUUID() };
      }
      return client.post<ChatMessage>(
        buildPath(["chat", project, "chats", chat, "messages"]),
        body,
        {
          idempotencyKey: pending.current.key,
        },
      );
    },
    onSuccess: (message) => {
      pending.current = null;
      const event = {
        id: "local",
        type: "chat.message",
        data: { project, chat, message },
      } as const;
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
  const newestAgent = messages.findLast((m) => m.author === "agent" && m.source === "chat");
  const chips = newestAgent?.quick_actions ?? [];

  const thinking = current?.agent_state === "thinking" || send.isPending;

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

  // An answer names the message of its card and the option: fogond writes the header the agent
  // reads (`reply_to`, `choice`) and, for a note on an issue, comments in that issue. It is
  // never a `steer`. The card's own `answer` comes with the thread, so it is read again.
  const answerOf = (message: ChatMessage) => (choice: string, text: string) => {
    void sendMessage({ text, in_reply_to: message.id, choice }).then((sent) => {
      if (sent) {
        void queryClient.invalidateQueries({ queryKey: keys.chatMessages(project, chat) });
      }
    });
  };

  let body: React.ReactNode;
  let footer: React.ReactNode;
  if (notSynced) {
    body = (
      <>
        <EmptyState
          variant="page"
          media={<Ember state="idle" perspective="agent" size={72} />}
          title={`${project} is not synced to Multica yet`}
          description="Its chat opens once the sync has created the project and its agent in Multica."
          action={<Button onClick={() => setSyncing(true)}>Review the sync</Button>}
        />
        <SyncDialog open={syncing} onOpenChange={setSyncing} />
      </>
    );
  } else if (list.isError) {
    body = (
      <FogondErrorNotice
        error={list.error}
        words={chatErrors(refused)}
        onRetry={() => void list.refetch()}
      />
    );
  } else if (chat === "" && list.isSuccess && list.data.chats.length > 0) {
    // The project's newest chat is the last one of the list (oldest first).
    const newest = list.data.chats[list.data.chats.length - 1];
    return (
      <Navigate
        to={`/chat/${encodeURIComponent(project)}/${encodeURIComponent(newest?.id ?? "")}`}
        replace
      />
    );
  } else if (create.isError) {
    body = (
      <FogondErrorNotice
        error={create.error}
        words={chatErrors(refused)}
        onRetry={() => create.mutate()}
      />
    );
  } else if (missing) {
    body = (
      <EmptyState
        variant="page"
        media={<Ember state="idle" perspective="agent" size={72} />}
        title="This chat does not exist"
        description="It may have been archived. Open the project's chats again."
        action={
          <Button asChild>
            <Link to={`/chat/${encodeURIComponent(project)}`}>Open {project}</Link>
          </Button>
        }
      />
    );
  } else if (list.isPending || current === undefined) {
    body = <ThreadSkeleton />;
  } else {
    const empty = history.isSuccess && messages.length === 0;
    // The composer is the page's pinned footer: the thread scrolls above it.
    body = (
      <div className="flex min-w-0 flex-1 flex-col">
        <ChatLinks project={project} chats={list.data?.chats ?? []} open={chat} />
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
          <FogondErrorNotice
            error={history.error}
            words={chatErrors(refused)}
            onRetry={() => void history.refetch()}
          />
        ) : null}
        {history.isPending && !history.isError ? <ThreadSkeleton /> : null}
        {empty ? (
          <EmptyState
            variant="page"
            media={<PerspectiveAvatar perspective="agent" size="xl" />}
            title="Say hello to your agent"
            description="Ask for a change, a status, or a decision."
          />
        ) : null}
        <ol className="flex min-w-0 flex-col pb-6" aria-label="Conversation">
          {threadRows(messages).map((row) =>
            row.kind === "day" ? (
              <DaySeparator key={row.key} label={row.label} as="li" className="mt-8 first:mt-0" />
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
            className="grid grid-cols-[2rem_minmax(0,1fr)] items-center gap-x-3 pb-6 text-body text-ink-muted"
          >
            <span className="flex justify-center">
              <Ember state="working" perspective="agent" size={32} label="Agent working" />
            </span>
            The agent is thinking…
          </p>
        ) : null}
      </div>
    );
    footer = (
      <>
        {send.isError ? <FogondErrorNotice error={send.error} words={chatErrors(refused)} /> : null}
        {chips.length > 0 ? (
          <ul className="flex flex-wrap gap-2" aria-label="Quick replies">
            {chips.map((chip) => (
              <li key={chip.label}>
                <QuickReply
                  disabled={send.isPending}
                  onClick={() => void sendMessage({ text: chip.label })}
                >
                  {chip.label}
                </QuickReply>
              </li>
            ))}
          </ul>
        ) : null}
        <Composer busy={send.isPending} disabled={false} onSend={(text) => sendMessage({ text })} />
      </>
    );
  }

  return (
    <Page
      ref={page}
      width="reading"
      align="center"
      onScrollCapture={onScroll}
      fill
      footer={footer}
      footerEdge="fade"
      header={
        <PageHeader
          leading={
            <PerspectiveAvatar
              perspective="agent"
              size="xl"
              {...(thinking ? { status: "cooking" as const } : {})}
            />
          }
          title="Agent"
          // The project this chat belongs to sits beside the name; under it, what this station is for you.
          status={
            <span className="inline-flex max-w-full min-w-0 items-center gap-1.5 text-body-sm text-ink-muted">
              <Monogram name={project} size="xs" />
              <span className="truncate">{project}</span>
            </span>
          }
          description="This project's agent: ask it for a change, a status, or a decision."
          actions={
            <>
              <PerspectivesRow lit={current?.perspectives ?? []} />
              <Button size="sm" disabled={create.isPending} onClick={() => create.mutate()}>
                New chat
              </Button>
            </>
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

/** The chats of the project, oldest first, when it has more than one: the open one is marked. */
function ChatLinks({
  project,
  chats,
  open,
}: {
  project: string;
  chats: readonly ChatEntry[];
  open: string;
}) {
  if (chats.length < 2) {
    return null;
  }
  return (
    <nav aria-label="Chats" className="pb-4">
      <ul className="flex flex-wrap gap-2">
        {chats.map((entry, index) => (
          <li key={entry.id}>
            <Link
              to={`/chat/${encodeURIComponent(project)}/${encodeURIComponent(entry.id)}`}
              aria-current={entry.id === open ? "page" : undefined}
              className="rounded-full border border-line px-3 py-1 text-body-sm text-ink-muted aria-[current=page]:border-fire aria-[current=page]:text-ink"
            >
              {`Chat ${index + 1}`}
            </Link>
          </li>
        ))}
      </ul>
    </nav>
  );
}
