import {
  Button,
  Card,
  CellValue,
  DataTable,
  type DataTableColumn,
  Dialog,
  DialogContent,
  DialogFooter,
  EmptyState,
  IconButton,
  List,
  ListRow,
  Notice,
  Page,
  PageHeader,
  Section,
  StatusBadge,
  Timestamp,
} from "@fogon/ui";
import { useMutation } from "@tanstack/react-query";
import { KeyRound, Plus, Trash2 } from "lucide-react";
import { useState } from "react";
import { useFogond } from "../../app/connection.tsx";
import { FogondErrorNotice, type FogondErrorWords } from "../../app/errors.tsx";
import { ErrorText, isForbidden } from "../../app/projects.tsx";
import {
  pendingCount,
  pendingLabel,
  type Secret,
  scopeLabel,
  secretsPath,
  useRefreshSecrets,
  useSecrets,
} from "./data.ts";
import { SecretDialog } from "./SecretDialog.tsx";

/** What the secrets screen says when a read fails (`app/errors.tsx` has the shared words). */
const SECRETS_ERRORS: FogondErrorWords = {
  what: "The secrets",
  setup: "Secrets show up",
  failed: "The secrets failed to load",
  codes: {
    not_supported: {
      title: "Secrets need a remote orchestrator",
      body: "A secret is encrypted to the keys of the runtimes that will use it, and the local orchestrator has no runtime keys yet. Connect Fogón to a remote orchestrator to manage secrets here.",
      tone: "warning",
    },
    forbidden: {
      title: "You are not allowed to see the secrets",
      body: "Secrets are for an admin of the workspace. Ask one to give you access.",
      tone: "warning",
    },
  },
};

/** "Delete secret": a confirm dialog that says who loses it. */
function DeleteSecretDialog({
  secret,
  workspace,
  onClose,
}: {
  secret: Secret;
  workspace: string | undefined;
  onClose: () => void;
}) {
  const client = useFogond();
  const refresh = useRefreshSecrets();
  const remove = useMutation({
    mutationFn: () => client.delete<undefined>(secretsPath(workspace, secret)),
    onSuccess: async () => {
      await refresh();
      onClose();
    },
  });
  return (
    <Dialog open onOpenChange={(open) => (open ? undefined : onClose())}>
      <DialogContent
        confirm
        title={`Delete ${secret.name}?`}
        description={`Every run of the ${scopeLabel(secret)} stops getting it. The orchestrator forgets its ciphertexts. This cannot be undone.`}
      >
        {remove.isError ? (
          <Notice
            title={
              isForbidden(remove.error)
                ? "You are not allowed to delete secrets"
                : "Fogón could not delete the secret"
            }
          >
            <ErrorText error={remove.error} />
          </Notice>
        ) : null}
        <DialogFooter>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="destructive" disabled={remove.isPending} onClick={() => remove.mutate()}>
            Delete secret
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

/**
 * The secrets of the workspace (S6, D143): what each belongs to, the runtimes that can open it and, in the warning
 * state, the runtimes that cannot yet because they registered after it was set. The value is typed once into a
 * masked field and never read back.
 */
export function Secrets() {
  const { workspace, filter, query } = useSecrets();
  const [creating, setCreating] = useState(false);
  const [resetting, setResetting] = useState<Secret | null>(null);
  const [deleting, setDeleting] = useState<Secret | null>(null);
  const secrets = query.data?.secrets;
  const runtimes = query.data?.runtimes ?? [];
  const pending = secrets === undefined ? 0 : pendingCount(secrets);

  const columns: DataTableColumn<Secret>[] = [
    {
      key: "name",
      header: "Secret",
      grow: true,
      sortValue: (secret) => secret.name,
      cell: (secret) => (
        <span className="flex min-w-0 items-center gap-2.5">
          <KeyRound size={16} strokeWidth={1.75} aria-hidden className="shrink-0 text-ink-faint" />
          <span className="truncate font-medium text-ink-foreground">{secret.name}</span>
        </span>
      ),
    },
    {
      key: "scope",
      header: "Belongs to",
      priority: "medium",
      width: "w-36",
      sortValue: (secret) => scopeLabel(secret),
      cell: (secret) => <span className="truncate">{scopeLabel(secret)}</span>,
    },
    {
      key: "state",
      header: "State",
      width: "w-52",
      cell: (secret) =>
        secret.pending.length > 0 ? (
          <StatusBadge size="sm" status="waiting" label={pendingLabel(secret.pending)} />
        ) : (
          <StatusBadge size="sm" status="done" label="Ready" />
        ),
    },
    {
      key: "runtimes",
      header: "Open by",
      priority: "low",
      width: "w-48",
      cell: (secret) => <CellValue value={secret.runtimes.join(", ") || null} />,
    },
    {
      key: "updated",
      header: "Updated",
      align: "end",
      priority: "low",
      width: "w-32",
      cell: (secret) =>
        secret.updated_at === null ? (
          <CellValue value={null} />
        ) : (
          <Timestamp at={secret.updated_at} />
        ),
    },
    {
      key: "actions",
      header: <span className="sr-only">Actions</span>,
      align: "end",
      width: "w-40",
      cell: (secret) => (
        <span className="flex items-center justify-end gap-1">
          <Button size="sm" onClick={() => setResetting(secret)}>
            {secret.pending.length > 0 ? "Set for pending" : "Set again"}
          </Button>
          <IconButton
            label={`Delete ${secret.name}`}
            variant="ghost"
            size="sm"
            onClick={() => setDeleting(secret)}
          >
            <Trash2 size={16} strokeWidth={1.75} aria-hidden />
          </IconButton>
        </span>
      ),
    },
  ];

  const header = (
    <PageHeader
      title="Secrets"
      description={
        workspace === "default"
          ? "Encrypted on this machine for the runtimes you pick; the orchestrator keeps ciphertext only."
          : `The secrets of the ${workspace} workspace, encrypted for the runtimes you pick.`
      }
      actions={
        query.isError ? undefined : (
          <Button size="lg" variant="primary" onClick={() => setCreating(true)}>
            <Plus size={16} strokeWidth={1.75} aria-hidden />
            New secret
          </Button>
        )
      }
    />
  );

  if (query.isError) {
    return (
      <Page header={header}>
        <FogondErrorNotice
          error={query.error}
          onRetry={() => void query.refetch()}
          words={SECRETS_ERRORS}
        />
      </Page>
    );
  }

  return (
    <Page header={header}>
      {pending > 0 ? (
        <Notice
          tone="warning"
          title={`${pending} ${pending === 1 ? "secret is" : "secrets are"} pending for a runtime`}
        >
          A runtime that registered after a secret was set cannot open it: the orchestrator never
          sees the value to encrypt it for that runtime. Set the secret again and tick the runtime.
        </Notice>
      ) : null}
      <Section title="Secrets" count={secrets?.length}>
        <DataTable
          surface="card"
          hideBelow={{ medium: "48rem", low: "64rem" }}
          label="Secrets"
          columns={columns}
          rows={secrets ?? []}
          rowKey={(secret) => secret.scope + secret.name}
          defaultSort={{ key: "name", direction: "ascending" }}
          loading={secrets === undefined}
          empty={
            <EmptyState
              title="No secrets yet"
              description="Give an agent or a project the keys it needs. Each run gets them as environment variables, never in the prompt."
              action={
                <Button variant="secondary" onClick={() => setCreating(true)}>
                  New secret
                </Button>
              }
            />
          }
        />
      </Section>
      <Section title="Runtimes" count={runtimes.length}>
        <Card padding="list">
          <List label="Runtimes">
            {runtimes.map((runtime) => (
              <ListRow
                key={runtime.name}
                title={runtime.name}
                description={
                  runtime.has_key
                    ? "Has a key: secrets can be encrypted for it"
                    : "No key yet: run `fogon runtime key` on it"
                }
                trailing={runtime.online ? "Online" : "Offline"}
              />
            ))}
          </List>
        </Card>
      </Section>
      {creating ? (
        <SecretDialog workspace={filter} runtimes={runtimes} onClose={() => setCreating(false)} />
      ) : null}
      {resetting === null ? null : (
        <SecretDialog
          workspace={filter}
          runtimes={runtimes}
          existing={resetting}
          onClose={() => setResetting(null)}
        />
      )}
      {deleting === null ? null : (
        <DeleteSecretDialog
          secret={deleting}
          workspace={filter}
          onClose={() => setDeleting(null)}
        />
      )}
    </Page>
  );
}
