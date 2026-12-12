import { Ember } from "@fogon/brand";
import { keys } from "@fogon/fogond-client";
import {
  Bubble,
  Button,
  DaySeparator,
  dayLabel,
  EmptyState,
  HOVER_GROUP,
  HoverTime,
  Monogram,
  Notice,
  Page,
  PageHeader,
  PerspectiveAvatar,
  ProposalCard,
  Select,
  Skeleton,
  TokenBudget,
} from "@fogon/ui";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useRef, useState } from "react";
import { Link, Navigate, useNavigate, useParams } from "react-router";
import { useConnectionState, useFogond } from "../../app/connection.tsx";
import { FogondErrorNotice, type FogondErrorWords } from "../../app/errors.tsx";
import { SyncDialog } from "../../app/ProjectSync.tsx";
import { useProjects } from "../../app/projects.tsx";
import { useWorkspaceScope } from "../../app/workspace-scope.ts";
import { type Agent, fetchAgents } from "../agents/data.ts";
import { AgentText } from "./AgentText.tsx";
import { Composer } from "./Composer.tsx";
import {
  awaitingTurn,
  type Conversation,
  type ConversationMessage,
  isBlocked,
  isFailureLine,
  openConversation,
  type Proposal,
  useConversation,
  useConversationActions,
  useConversations,
  useProposals,
  useThread,
} from "./conversations.ts";

/** What the chat says when a request fails. */
const CHAT_ERRORS: FogondErrorWords = {
  what: "The chat",
  setup: "The chat opens",
  codes: {
    not_allowed: {
      title: "The chat is not available",
      body: "This project is not on the orchestrator yet, so there is no agent to talk to.",
    },
    not_found: {
      title: "Fogón does not know this conversation",
      body: "Check the project name, or open another conversation of the project.",
    },
    agent_deleted: {
      title: "This conversation's agent was deleted",
      body: "Its history stays here to read. Open a new conversation with another agent.",
    },
    budget_exhausted: {
      title: "This conversation spent its token budget",
      body: "It takes no more messages. Open a new conversation, or raise the agent's talk budget.",
    },
    conflict: {
      title: "That did not go through",
      body: "The conversation is closed, or the proposal was already decided. It is refreshed now.",
    },
  },
};

/** The agents that can talk about `project`: assigned to it, the project's default first. */
function agentsOf(agents: readonly Agent[], project: string): Agent[] {
  const mine = agents.filter((agent) => agent.projects.includes(project));
  return [...mine].sort(
    (a, b) => Number(b.default_for.includes(project)) - Number(a.default_for.includes(project)),
  );
}

/** The label of a conversation in the picker: its title and the agent. */
function label(conversation: Conversation): string {
  return `${conversation.title} · ${conversation.agent}`;
}

/**
 * The project's conversations (S9, D145). `/chat/:project` opens the newest conversation, or asks to start one;
 * `/chat/:project/:conversation` is that conversation. An agent may offer a ticket inside it: nothing exists until
 * the person confirms the proposal, and then the ticket links back here.
 */
export function Chat() {
  const { project = "", conversation: openId = "" } = useParams();
  const navigate = useNavigate();
  const client = useFogond();
  const queryClient = useQueryClient();
  const connection = useConnectionState();
  const scope = useWorkspaceScope();
  const projects = useProjects();
  const entry = projects.data?.projects.find((candidate) => candidate.name === project);
  const notSynced = entry !== undefined && !entry.chat;
  const workspace = entry?.workspace ?? scope.current;
  const [syncing, setSyncing] = useState(false);
  const [agentName, setAgentName] = useState<string | undefined>(undefined);
  const ready = connection.kind === "connected" && !connection.setupMode && !projects.isPending;

  const list = useConversations(workspace, project, ready && !notSynced);
  const current = openId === "" ? undefined : list.data?.find((c) => c.id === openId);
  const thread = useThread(workspace, openId, false);
  const awaiting = awaitingTurn(thread.data ?? []);
  const polled = useConversation(workspace, openId, awaiting);
  const polledThread = useThread(workspace, openId, awaiting);
  const proposals = useProposals(workspace, openId, awaiting);
  const messages: ConversationMessage[] = polledThread.data ?? thread.data ?? [];
  const live: Conversation | undefined = polled.data ?? current;
  const { post, decide } = useConversationActions(workspace, openId);

  // The agents are asked for only when a conversation has to be started from nothing; a new conversation from an
  // open one goes to the same agent.
  const agents = useQuery({
    queryKey: keys.agents(workspace),
    queryFn: () => fetchAgents(client, workspace),
    enabled: list.isSuccess && list.data.length === 0,
  });
  const usable = agentsOf(agents.data ?? [], project);
  const chosen = agentName ?? live?.agent ?? usable[0]?.name;

  const create = useMutation({
    mutationFn: (agent: string) => openConversation(client, workspace, agent, project),
    onSuccess: (created) => {
      void queryClient.invalidateQueries({ queryKey: ["fogond", "conversations"] });
      void navigate(`/chat/${encodeURIComponent(project)}/${encodeURIComponent(created.id)}`);
    },
  });

  // Follow the thread to its end when something new arrives.
  const end = useRef<HTMLDivElement>(null);
  const count = messages.length + (proposals.data?.length ?? 0);
  // biome-ignore lint/correctness/useExhaustiveDependencies: scrolls when the thread grows
  useEffect(() => {
    end.current?.scrollIntoView?.({ block: "end" });
  }, [count]);

  // `/chat/:project` with conversations opens the newest one.
  const newest = list.data?.[0];
  if (openId === "" && newest !== undefined) {
    return <Navigate to={`/chat/${encodeURIComponent(project)}/${newest.id}`} replace />;
  }

  let body: React.ReactNode;
  let footer: React.ReactNode = null;
  if (notSynced) {
    body = (
      <EmptyState
        variant="page"
        media={<Ember state="idle" perspective="agent" size={72} />}
        title={`${project} is not synced yet`}
        description="Sync it with the orchestrator so its agent can talk."
        action={<Button onClick={() => setSyncing(true)}>Review the sync</Button>}
      />
    );
  } else if (list.isError) {
    body = (
      <FogondErrorNotice
        error={list.error}
        words={CHAT_ERRORS}
        onRetry={() => void list.refetch()}
      />
    );
  } else if (list.isPending || (list.data?.length === 0 && agents.isPending)) {
    body = <ThreadSkeleton />;
  } else if (openId === "" || (live === undefined && current === undefined && polled.isError)) {
    body = (
      <EmptyState
        variant="page"
        media={<PerspectiveAvatar perspective="agent" size="xl" />}
        title={openId === "" ? "Start a conversation" : "This conversation does not exist"}
        description={
          usable.length === 0
            ? "No agent is assigned to this project yet. Assign one in the agents screen."
            : "Talk it through with the agent. When it is ready, it proposes a ticket and you decide."
        }
        action={
          usable.length === 0 ? undefined : (
            <div className="flex flex-wrap items-center justify-center gap-2">
              {usable.length > 1 ? (
                <Select
                  label="Agent"
                  size="sm"
                  value={chosen}
                  onValueChange={setAgentName}
                  options={usable.map((agent) => ({ value: agent.name, label: agent.name }))}
                />
              ) : null}
              <Button
                disabled={create.isPending || chosen === undefined}
                onClick={() => chosen !== undefined && create.mutate(chosen)}
              >
                New conversation
              </Button>
            </div>
          )
        }
      />
    );
  } else if (live === undefined) {
    body = <ThreadSkeleton />;
  } else {
    body = (
      <div className="flex min-w-0 flex-1 flex-col">
        {list.data.length > 1 ? (
          <div className="pb-4">
            <Select
              label="Conversation"
              size="sm"
              value={live.id}
              onValueChange={(id) =>
                void navigate(`/chat/${encodeURIComponent(project)}/${encodeURIComponent(id)}`)
              }
              options={list.data.map((c) => ({ value: c.id, label: label(c) }))}
            />
          </div>
        ) : null}
        {thread.isError ? (
          <FogondErrorNotice
            error={thread.error}
            words={CHAT_ERRORS}
            onRetry={() => void thread.refetch()}
          />
        ) : null}
        {thread.isPending ? <ThreadSkeleton /> : null}
        {thread.isSuccess && messages.length === 0 ? (
          <EmptyState
            variant="page"
            media={<PerspectiveAvatar perspective="agent" size="xl" />}
            title="Say hello to your agent"
            description="Ask a question about the project, or talk a change through."
          />
        ) : null}
        <ol className="flex min-w-0 flex-col gap-1 pb-6" aria-label="Conversation">
          {messages.map((message, index) => (
            <MessageRow
              key={message.seq}
              message={message}
              agent={live.agent}
              first={messages[index - 1]?.author !== message.author}
              newDay={
                index === 0 ||
                new Date(messages[index - 1]?.created_at ?? 0).toDateString() !==
                  new Date(message.created_at).toDateString()
              }
            />
          ))}
        </ol>
        {(proposals.data ?? []).map((proposal) => (
          <ProposalView
            key={proposal.id}
            proposal={proposal}
            blocked={decide.isPending}
            onDecide={(verb) => decide.mutate({ proposal: proposal.id, verb })}
          />
        ))}
        {decide.isError ? <FogondErrorNotice error={decide.error} words={CHAT_ERRORS} /> : null}
        {awaiting ? (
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
        <div ref={end} />
      </div>
    );
    footer = (
      <>
        {post.isError ? <FogondErrorNotice error={post.error} words={CHAT_ERRORS} /> : null}
        <BlockedLine conversation={live} />
        <TokenBudget spent={live.spent_tokens} budget={live.budget_tokens} />
        <Composer
          busy={post.isPending}
          disabled={isBlocked(live)}
          onSend={async (text) => {
            try {
              await post.mutateAsync(text);
              return true;
            } catch {
              return false;
            }
          }}
        />
      </>
    );
  }

  return (
    <Page
      width="reading"
      align="center"
      fill
      footer={footer}
      footerEdge="fade"
      header={
        <PageHeader
          leading={
            <PerspectiveAvatar
              perspective="agent"
              size="xl"
              {...(awaiting ? { status: "cooking" as const } : {})}
            />
          }
          title={live?.agent ?? "Agent"}
          status={
            <span className="inline-flex max-w-full min-w-0 items-center gap-1.5 text-body-sm text-ink-muted">
              <Monogram name={project} size="xs" />
              <span className="truncate">{project}</span>
            </span>
          }
          description="Talk with this project's agent: ask, think it through, and decide what becomes a ticket."
          actions={
            <>
              <Button asChild size="sm">
                <Link to={`/projects/${encodeURIComponent(project)}`}>Settings</Link>
              </Button>
              {live === undefined ? null : (
                <Button
                  size="sm"
                  disabled={create.isPending}
                  onClick={() => create.mutate(live.agent)}
                >
                  New conversation
                </Button>
              )}
            </>
          }
        />
      }
    >
      {body}
      <SyncDialog open={syncing} onOpenChange={setSyncing} />
    </Page>
  );
}

/** Why the composer is off, when it is. */
function BlockedLine({ conversation }: { conversation: Conversation }) {
  if (conversation.agent_deleted) {
    return (
      <Notice tone="warning" title="This conversation's agent was deleted">
        Its history stays here to read. Open a new conversation to go on.
      </Notice>
    );
  }
  if (conversation.status === "closed") {
    return (
      <Notice tone="warning" title="This conversation is closed">
        It takes no more messages. Open a new conversation to go on.
      </Notice>
    );
  }
  if (conversation.spent_tokens >= conversation.budget_tokens) {
    return (
      <Notice tone="warning" title="This conversation spent its token budget">
        It takes no more messages. Open a new conversation, or raise the agent's talk budget.
      </Notice>
    );
  }
  return null;
}

/** One message: the human's as a bubble on the right, the agent's as text beside its avatar. */
function MessageRow({
  message,
  agent,
  first,
  newDay,
}: {
  message: ConversationMessage;
  agent: string;
  first: boolean;
  newDay: boolean;
}) {
  const day = newDay ? (
    <DaySeparator label={dayLabel(message.created_at) ?? ""} as="li" className="mt-8 first:mt-0" />
  ) : null;
  if (message.author === "human") {
    return (
      <>
        {day}
        <li
          data-author="human"
          className={`${HOVER_GROUP} flex min-w-0 flex-col items-end ${first ? "mt-6" : "mt-1"}`}
        >
          {first ? <span className="sr-only">You</span> : null}
          <div className="flex max-w-[85%] min-w-0 items-end gap-2">
            <HoverTime at={message.created_at} />
            <Bubble>
              <AgentText text={message.text} />
            </Bubble>
          </div>
        </li>
      </>
    );
  }
  const failure = isFailureLine(message);
  return (
    <>
      {day}
      <li
        data-author="agent"
        data-failure={failure ? "true" : undefined}
        className={`${HOVER_GROUP} grid min-w-0 grid-cols-[2.5rem_minmax(0,1fr)_auto] gap-x-3 ${first ? "mt-6" : "mt-1"}`}
      >
        <div className="flex justify-center">
          {first ? <PerspectiveAvatar perspective="agent" agent={agent} size="xl" /> : null}
        </div>
        <div className="flex min-w-0 flex-col gap-2">
          {first ? <p className="min-h-8 pt-1 font-semibold text-ink-foreground">{agent}</p> : null}
          <div className={failure ? "text-status-failed" : undefined}>
            <AgentText text={message.text} />
          </div>
        </div>
        <div className="pt-0.5">{first ? null : <HoverTime at={message.created_at} />}</div>
      </li>
    </>
  );
}

/** A proposal in the thread: Confirm and Reject while pending, the ticket's link after. */
function ProposalView({
  proposal,
  blocked,
  onDecide,
}: {
  proposal: Proposal;
  blocked: boolean;
  onDecide: (verb: "confirm" | "reject") => void;
}) {
  const children = proposal.children;
  return (
    <div className="pb-4 pl-[3.25rem]">
      <ProposalCard
        title={proposal.ticket.title}
        {...(proposal.ticket.description === undefined
          ? {}
          : { description: proposal.ticket.description })}
        criteria={proposal.ticket.acceptance_criteria}
        state={proposal.status}
        more={
          children.length === 0 ? undefined : (
            <ul aria-label="Tickets for other projects" className="flex flex-col gap-2">
              {children.map((child) => (
                <li
                  key={`${child.project}/${child.title}`}
                  className="rounded-control border border-line p-2 text-body-sm"
                >
                  <span className="font-medium text-ink-foreground">{child.title}</span>
                  <span className="text-ink-faint"> in {child.project}</span>
                </li>
              ))}
            </ul>
          )
        }
        actions={
          <>
            <Button
              variant="primary"
              size="sm"
              disabled={blocked}
              onClick={() => onDecide("confirm")}
            >
              Confirm
            </Button>
            <Button size="sm" variant="ghost" disabled={blocked} onClick={() => onDecide("reject")}>
              Reject
            </Button>
          </>
        }
        outcome={
          proposal.status === "confirmed" ? (
            <span className="flex flex-wrap gap-x-3">
              {proposal.tickets.map((ticket) => (
                <Link
                  key={ticket.key}
                  to={`/pass/${encodeURIComponent(ticket.key)}`}
                  className="font-medium text-ink-foreground underline underline-offset-4"
                >
                  {ticket.key}
                </Link>
              ))}
              <span>created and queued.</span>
            </span>
          ) : (
            "Nothing was created."
          )
        }
      />
    </div>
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
