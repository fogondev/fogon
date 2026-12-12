import {
  Button,
  Checkbox,
  Dialog,
  DialogContent,
  DialogFooter,
  FieldError,
  FieldHint,
  Input,
  Notice,
  SegmentedControl,
  Select,
} from "@fogon/ui";
import { useMutation } from "@tanstack/react-query";
import { useState } from "react";
import { useFogond } from "../../app/connection.tsx";
import { ErrorText, isForbidden, useProjects } from "../../app/projects.tsx";
import { useAgents } from "../agents/data.ts";
import {
  isSecretName,
  type Secret,
  type SecretRuntime,
  secretsPath,
  useRefreshSecrets,
} from "./data.ts";

const KINDS = [
  { value: "project", label: "Project" },
  { value: "agent", label: "Agent" },
] as const;

/** The body of `setSecret`. It holds the value: never log it, never keep it past the request. */
interface SetBody {
  scope: string;
  name: string;
  value: string;
  runtimes?: string[];
}

/**
 * "New secret", or "Set again" for one that exists (its scope and name are fixed). The value is a masked field that
 * goes to `fogond` once, in the request, and is cleared when the request ends: nothing shows it again. It is
 * encrypted on this machine for the runtimes ticked; setting a secret again replaces it for every runtime, so the
 * ones left unticked lose it.
 */
export function SecretDialog({
  workspace,
  runtimes,
  existing,
  onClose,
}: {
  workspace: string | undefined;
  runtimes: readonly SecretRuntime[];
  existing?: Secret;
  onClose: () => void;
}) {
  const client = useFogond();
  const refresh = useRefreshSecrets();
  const agents = useAgents().query.data ?? [];
  const projects = useProjects().data?.projects ?? [];
  const keyed = runtimes.filter((runtime) => runtime.has_key);
  const [kind, setKind] = useState<"agent" | "project">(
    existing === undefined ? "project" : (existing.kind as "agent" | "project"),
  );
  const [picked, setPicked] = useState<string | null>(existing?.owner ?? null);
  const [name, setName] = useState(existing?.name ?? "");
  const [value, setValue] = useState("");
  const [chosen, setChosen] = useState<ReadonlySet<string>>(
    new Set(keyed.map((runtime) => runtime.name)),
  );
  const owners = kind === "agent" ? agents.map((a) => a.name) : projects.map((p) => p.name);
  const owner = picked ?? owners[0];
  const nameValid = isSecretName(name);
  const valueValid = value !== "" && !/[\r\n\0]/.test(value);
  const everyone = keyed.every((runtime) => chosen.has(runtime.name));
  const ready = nameValid && valueValid && owner !== undefined && chosen.size > 0;

  // The request body holds the value: with no cache time the mutation (and its variables) is
  // dropped as soon as the dialog closes, instead of lingering in the query client.
  const save = useMutation({
    mutationFn: (body: SetBody) => client.post<Secret>(secretsPath(workspace), body),
    gcTime: 0,
    onSuccess: async () => {
      setValue("");
      await refresh();
      onClose();
    },
    onSettled: () => setValue(""),
  });

  const submit = () => {
    if (!ready || owner === undefined) {
      return;
    }
    save.mutate({
      scope: `${kind}:${owner}`,
      name,
      value,
      ...(everyone ? {} : { runtimes: [...chosen] }),
    });
  };

  return (
    <Dialog open onOpenChange={(open) => (open ? undefined : onClose())}>
      <DialogContent
        title={existing === undefined ? "New secret" : `Set ${existing.name} again`}
        description="Encrypted on this machine for the runtimes you tick. The orchestrator only keeps ciphertext, and nothing shows the value again."
      >
        <form
          className="flex flex-col gap-4"
          autoComplete="off"
          onSubmit={(event) => {
            event.preventDefault();
            submit();
          }}
        >
          {existing === undefined ? (
            <>
              <div className="flex flex-col gap-1.5">
                <span className="text-body-sm text-ink-muted">Belongs to</span>
                <SegmentedControl
                  label="Belongs to"
                  value={kind}
                  onValueChange={(next) => {
                    setKind(next as "agent" | "project");
                    setPicked(null);
                  }}
                  options={KINDS}
                />
              </div>
              <div className="flex flex-col gap-1.5">
                <label htmlFor="secret-owner" className="text-body-sm text-ink-muted">
                  {kind === "agent" ? "Agent" : "Project"}
                </label>
                {owners.length === 0 ? (
                  <FieldHint>{`There is no ${kind} in this workspace yet.`}</FieldHint>
                ) : (
                  <Select
                    id="secret-owner"
                    value={owner}
                    onValueChange={setPicked}
                    options={owners.map((entry) => ({ value: entry, label: entry }))}
                  />
                )}
              </div>
              <div className="flex flex-col gap-1.5">
                <label htmlFor="secret-name" className="text-body-sm text-ink-muted">
                  Name
                </label>
                <Input
                  id="secret-name"
                  value={name}
                  onChange={(event) => setName(event.target.value)}
                  autoComplete="off"
                  spellCheck={false}
                  placeholder="API_KEY"
                  aria-invalid={name !== "" && !nameValid}
                  aria-describedby="secret-name-help"
                />
                {name !== "" && !nameValid ? (
                  <FieldError id="secret-name-help">
                    Use letters, digits and _ (up to 64), not starting with a digit and never
                    FOGON_.
                  </FieldError>
                ) : (
                  <FieldHint id="secret-name-help">
                    The variable the run sees. A project secret wins over an agent's of the same
                    name.
                  </FieldHint>
                )}
              </div>
            </>
          ) : null}
          <div className="flex flex-col gap-1.5">
            <label htmlFor="secret-value" className="text-body-sm text-ink-muted">
              Value
            </label>
            <Input
              id="secret-value"
              type="password"
              value={value}
              onChange={(event) => setValue(event.target.value)}
              autoComplete="off"
              autoCorrect="off"
              spellCheck={false}
              aria-describedby="secret-value-help"
            />
            <FieldHint id="secret-value-help">One line. It is never shown again.</FieldHint>
          </div>
          <fieldset className="flex flex-col gap-2">
            <legend className="mb-1 text-body-sm text-ink-muted">Runtimes that can open it</legend>
            {runtimes.length === 0 ? (
              <FieldHint>
                No runtime has registered yet: there is nobody to encrypt it to.
              </FieldHint>
            ) : (
              runtimes.map((runtime) => (
                <Checkbox
                  key={runtime.name}
                  label={runtime.name}
                  description={
                    runtime.has_key
                      ? runtime.online
                        ? "Online"
                        : "Offline"
                      : "No key yet: run `fogon runtime key` on it"
                  }
                  disabled={!runtime.has_key}
                  checked={runtime.has_key && chosen.has(runtime.name)}
                  onCheckedChange={(on) =>
                    setChosen((now) => {
                      const next = new Set(now);
                      if (on) {
                        next.add(runtime.name);
                      } else {
                        next.delete(runtime.name);
                      }
                      return next;
                    })
                  }
                />
              ))
            )}
            {existing !== undefined && existing.pending.length > 0 ? (
              <FieldHint>{`Pending for ${existing.pending.join(", ")}: ticked here, they get it now.`}</FieldHint>
            ) : null}
            {existing !== undefined && !everyone ? (
              <FieldHint>{`Setting it again replaces every copy: ${keyed
                .filter((runtime) => !chosen.has(runtime.name))
                .map((runtime) => runtime.name)
                .join(", ")} will lose it.`}</FieldHint>
            ) : null}
          </fieldset>
          {save.isError ? (
            <Notice
              title={
                isForbidden(save.error)
                  ? "You are not allowed to set secrets"
                  : "Fogón could not set the secret"
              }
            >
              <ErrorText error={save.error} />
            </Notice>
          ) : null}
          <DialogFooter>
            <Button type="button" onClick={onClose}>
              Cancel
            </Button>
            <Button type="submit" variant="primary" disabled={!ready || save.isPending}>
              {existing === undefined ? "Set secret" : "Set again"}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
