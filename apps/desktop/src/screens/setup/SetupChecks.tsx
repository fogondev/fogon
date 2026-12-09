import { type components, FogondError } from "@fogon/fogond-client";
import { Button, Chip, type ChipTone, Notice, SectionHeading } from "@fogon/ui";
import type { ReactNode } from "react";
import { CopyCommand } from "../../app/CopyCommand.tsx";
import { fixFor } from "./fixes.ts";
import { useKitchen, useRunDoctor, useSetupCheck, useSetupOrchestrator } from "./queries.ts";

type Schemas = components["schemas"];

const NAMES: Record<string, string> = {
  claude: "Claude Code",
  codex: "Codex",
  gemini: "Gemini CLI",
  gh: "GitHub CLI",
};

function errorCode(error: unknown): string {
  return error instanceof FogondError ? error.code : "unknown";
}

/** The URL without a user name or password (they could be in a hand-written `factory.yaml`). */
export function displayUrl(raw: string | null): string {
  if (raw === null) {
    return "";
  }
  try {
    const url = new URL(raw);
    return `${url.protocol}//${url.host}${url.pathname === "/" ? "" : url.pathname}`;
  } catch {
    return "(unreadable)";
  }
}

function ReadError({ block, error, retry }: { block: string; error: unknown; retry: () => void }) {
  return (
    <Notice
      title={`Could not read ${block}: ${errorCode(error)}`}
      action={
        <Button size="sm" onClick={retry}>
          Try again
        </Button>
      }
    />
  );
}

function FixLine({ fix }: { fix: { label: string; command: string } | undefined }) {
  if (fix === undefined) {
    return null;
  }
  return (
    <div className="flex flex-col gap-1">
      <span className="text-body-sm text-ink-muted">{fix.label}</span>
      <CopyCommand command={fix.command} />
    </div>
  );
}

function ToolRow({
  id,
  installed,
  signedIn,
  missingTone,
}: {
  id: string;
  installed: boolean;
  signedIn: boolean | null;
  missingTone: ChipTone;
}) {
  let signed: ReactNode = null;
  if (installed) {
    if (signedIn === null) {
      signed = <Chip tone="neutral">Signed in: unknown</Chip>;
    } else {
      signed = (
        <Chip tone={signedIn ? "success" : "warning"}>
          {signedIn ? "Signed in" : "Not signed in"}
        </Chip>
      );
    }
  }
  return (
    <li className="flex flex-col gap-2 py-2">
      <div className="flex flex-wrap items-center gap-2">
        <span className="font-medium break-words">{NAMES[id] ?? id}</span>
        <Chip tone={installed ? "success" : missingTone}>
          {installed ? "Installed" : "Not installed"}
        </Chip>
        {signed}
      </div>
      {installed && signedIn === null ? (
        <p className="text-body-sm text-ink-muted">
          Fogón cannot see this sign-in; if the CLI works in a terminal, it is fine.
        </p>
      ) : null}
      <FixLine fix={fixFor(id, { installed, signedIn })} />
    </li>
  );
}

function Stove() {
  const check = useSetupCheck();
  return (
    <section className="flex flex-col gap-2">
      <SectionHeading>Stove</SectionHeading>
      {check.isError ? (
        <ReadError block="the stove" error={check.error} retry={() => void check.refetch()} />
      ) : check.data === undefined ? null : (
        <>
          <ul className="divide-y divide-surface-border">
            {check.data.providers.map((p) => (
              <ToolRow
                key={p.name}
                id={p.name}
                installed={p.installed}
                signedIn={p.signed_in}
                missingTone="warning"
              />
            ))}
            <ToolRow
              id="gh"
              installed={check.data.gh.installed}
              signedIn={check.data.gh.signed_in}
              missingTone="failed"
            />
          </ul>
          <p className="text-body-sm text-ink-muted">
            Fogón needs gh signed in and at least one provider CLI signed in for the agents that use
            it.
          </p>
        </>
      )}
    </section>
  );
}

function Orchestrator({ setupMode }: { setupMode: boolean }) {
  const info = useSetupOrchestrator();
  const data = info.data;
  return (
    <section className="flex flex-col gap-2">
      <SectionHeading>Orchestrator</SectionHeading>
      {info.isError ? (
        <ReadError block="the orchestrator" error={info.error} retry={() => void info.refetch()} />
      ) : data === undefined ? null : (
        <>
          {setupMode ? (
            <p>No kitchen yet</p>
          ) : (
            <>
              <p className="break-words">URL: {displayUrl(data.url)}</p>
              <p className="break-words">Workspace: {data.workspace}</p>
              <p>
                <Chip tone={data.token_stored ? "success" : "warning"}>
                  Token stored: {data.token_stored ? "yes" : "no"}
                </Chip>
              </p>
            </>
          )}
          <FixLine fix={fixFor("orchestrator", { setupMode, tokenStored: data.token_stored })} />
        </>
      )}
    </section>
  );
}

function Kitchen() {
  const kitchen = useKitchen();
  return (
    <section className="flex flex-col gap-2">
      <SectionHeading>Kitchen</SectionHeading>
      {kitchen.isError ? (
        <ReadError block="the kitchen" error={kitchen.error} retry={() => void kitchen.refetch()} />
      ) : kitchen.data === undefined ? null : (
        <>
          <p>
            {kitchen.data.projects.length} projects · {kitchen.data.agents.length} agents ·{" "}
            {kitchen.data.runtimes.length} runtimes
          </p>
          <ul className="text-ink-muted">
            {kitchen.data.projects.map((project) => (
              <li key={project.name} className="break-words">
                {project.name}
              </li>
            ))}
          </ul>
        </>
      )}
    </section>
  );
}

const CHECK_TONES: Record<string, ChipTone> = {
  passed: "success",
  failed: "failed",
  skipped: "neutral",
};

function DoctorReport({ report }: { report: Schemas["DoctorReport"] }) {
  return (
    <div className="flex flex-col gap-2">
      <div>
        <Chip tone={report.healthy ? "success" : "failed"}>
          {report.healthy ? "All checks passed" : "Some checks failed"}
        </Chip>
      </div>
      <ul className="divide-y divide-surface-border">
        {report.checks.map((check, index) => (
          // biome-ignore lint/suspicious/noArrayIndexKey: checks have no id and keep the order received
          <li key={index} className="flex flex-wrap items-baseline gap-2 py-2">
            <Chip tone={CHECK_TONES[check.status] ?? "neutral"}>{check.status}</Chip>
            <span className="font-medium break-words">{check.name}</span>
            <span className="text-ink-muted break-words">{check.detail}</span>
          </li>
        ))}
      </ul>
      {report.notes.map((note, index) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: notes have no id and keep the order received
        <p key={index} className="text-body-sm text-ink-muted break-words">
          {note}
        </p>
      ))}
    </div>
  );
}

function DoctorError({ error }: { error: unknown }) {
  const code = errorCode(error);
  if (code === "setup_required") {
    return (
      <Notice tone="warning" title="The kitchen is not set up yet.">
        <FixLine fix={fixFor("orchestrator", { setupMode: true, tokenStored: false })} />
      </Notice>
    );
  }
  if (code === "orchestrator_unavailable") {
    return <Notice title="Multica did not answer. Try again in a moment." />;
  }
  return <Notice title={`The doctor could not run: ${code}`} />;
}

function Doctor() {
  const doctor = useRunDoctor();
  return (
    <section className="flex flex-col gap-2">
      <SectionHeading>Doctor</SectionHeading>
      <div>
        <Button
          variant="primary"
          disabled={doctor.isPending}
          onClick={() => {
            if (!doctor.isPending) {
              doctor.mutate();
            }
          }}
        >
          {doctor.isPending ? "Running…" : "Run doctor"}
        </Button>
      </div>
      {doctor.isError ? <DoctorError error={doctor.error} /> : null}
      {doctor.data === undefined ? null : <DoctorReport report={doctor.data} />}
    </section>
  );
}

/** The read-only checks: stove, orchestrator, and (outside setup mode) the kitchen summary and the doctor. */
export function SetupChecks({ setupMode }: { setupMode: boolean }) {
  const check = useSetupCheck();
  const orchestrator = useSetupOrchestrator();
  return (
    <div className="flex flex-col gap-6 text-left">
      <Stove />
      <Orchestrator setupMode={setupMode} />
      {setupMode ? (
        <p className="text-ink-muted">The doctor runs once the kitchen is set up.</p>
      ) : (
        <>
          <Kitchen />
          <Doctor />
        </>
      )}
      <div>
        <Button
          size="sm"
          onClick={() => {
            void check.refetch();
            void orchestrator.refetch();
          }}
        >
          Check again
        </Button>
      </div>
    </div>
  );
}
