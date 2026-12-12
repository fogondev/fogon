import {
  Button,
  Card,
  Chip,
  FieldError,
  FieldHint,
  IconButton,
  Input,
  List,
  ListRow,
  SegmentedControl,
  Tag,
} from "@fogon/ui";
import { Trash2 } from "lucide-react";
import { type KeyboardEvent, useState } from "react";
import {
  type AgentMcpServer,
  FOGON_SERVER,
  isMcpServerName,
  isMcpUrl,
  isSecretName,
  isToolName,
  words,
} from "./data.ts";

const TRANSPORTS = [
  { value: "stdio", label: "Command" },
  { value: "http", label: "URL" },
] as const;

/** What the add form holds: every field as text. */
interface NewServer {
  name: string;
  transport: "stdio" | "http";
  command: string;
  args: string;
  install: string;
  url: string;
  secrets: string;
  tools: string;
}

const EMPTY: NewServer = {
  name: "",
  transport: "stdio",
  command: "",
  args: "",
  install: "",
  url: "",
  secrets: "",
  tools: "",
};

/** The server the form describes, or why it is not one yet (the first problem, in the human's words). */
function serverOf(form: NewServer, taken: string[]): AgentMcpServer | string | null {
  const name = form.name.trim();
  if (name === "") {
    return null;
  }
  if (name === FOGON_SERVER) {
    return "fogon is always present and cannot be declared.";
  }
  if (!isMcpServerName(name)) {
    return "Use a-z, 0-9 and dashes, up to 32 characters.";
  }
  if (taken.includes(name)) {
    return "This agent already has a server with that name.";
  }
  const secrets = words(form.secrets);
  const tools = words(form.tools);
  if (!secrets.every(isSecretName)) {
    return "A secret is a name such as ACME_TOKEN (not starting with FOGON_).";
  }
  if (!tools.every(isToolName)) {
    return "Name each tool with letters, digits, dashes or underscores: there is no wildcard.";
  }
  const common = { name, secrets, tools };
  if (form.transport === "http") {
    const url = form.url.trim();
    if (url === "") {
      return null;
    }
    if (!isMcpUrl(url)) {
      return "Use an https URL (http only for localhost).";
    }
    if (secrets.length > 1) {
      return "An http server takes one secret at most.";
    }
    return { ...common, transport: "http", url };
  }
  const command = form.command.trim();
  if (command === "") {
    return null;
  }
  if (/\s/.test(command) || command.startsWith("-")) {
    return "The command is one word: put its arguments in Arguments.";
  }
  const install = form.install.trim();
  return {
    ...common,
    transport: "stdio",
    command,
    args: words(form.args, /\s+/),
    ...(install === "" ? {} : { install }),
  };
}

/** One line about where a server goes. */
function target(server: AgentMcpServer): string {
  return server.transport === "http"
    ? `http ${server.url ?? ""}`
    : `stdio ${[server.command, ...(server.args ?? [])].join(" ")}`;
}

/**
 * The MCP servers of an agent (S7, D144): `fogon` is always on, the rest are declared here with the secrets they need
 * (by name) and the tools the agent may call. A tool that is not listed is blocked and logged, so a server with no
 * tools is declared but allows none. A `stdio` server's install command runs once when its sandbox is made.
 */
export function McpServers({
  servers,
  onChange,
}: {
  servers: AgentMcpServer[];
  onChange: (servers: AgentMcpServer[]) => void;
}) {
  const [form, setForm] = useState<NewServer>(EMPTY);
  const taken = servers.map((server) => server.name);
  const parsed = serverOf(form, taken);
  const problem = typeof parsed === "string" ? parsed : null;
  const ready = parsed !== null && typeof parsed !== "string";
  const set = <K extends keyof NewServer>(key: K, value: NewServer[K]) =>
    setForm((old) => ({ ...old, [key]: value }));
  const add = () => {
    if (ready) {
      onChange([...servers, parsed]);
      setForm(EMPTY);
    }
  };
  // Enter in this form adds the server; the agent's own form is saved with its button.
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key === "Enter") {
      event.preventDefault();
      add();
    }
  };
  return (
    <fieldset className="m-0 flex min-w-0 flex-col gap-3 border-0 p-0">
      <div className="flex flex-col gap-1">
        <legend className="p-0 text-body-sm text-ink-muted">MCP servers</legend>
        <FieldHint>
          What the agent can call besides Fogón's own tools. Only the tools you list can be called;
          anything else is blocked and shows in the run's log.
        </FieldHint>
      </div>
      <Card padding="list">
        <List label="MCP servers">
          <ListRow
            title={FOGON_SERVER}
            description="Fogón's own tools. It cannot be removed."
            trailing={<Chip size="sm">Always on</Chip>}
          />
          {servers.map((server) => (
            <ListRow
              key={server.name}
              title={server.name}
              description={target(server)}
              body={
                <span className="flex flex-wrap items-center gap-1.5">
                  {(server.tools ?? []).length === 0 ? (
                    <span className="text-body-sm text-ink-muted">
                      No tools: every call blocked
                    </span>
                  ) : (
                    (server.tools ?? []).map((tool) => <Tag key={tool}>{tool}</Tag>)
                  )}
                  {(server.secrets ?? []).map((secret) => (
                    <Chip key={secret} size="sm">
                      {secret}
                    </Chip>
                  ))}
                </span>
              }
              trailing={
                <IconButton
                  label={`Remove ${server.name}`}
                  onClick={() => onChange(servers.filter((other) => other.name !== server.name))}
                >
                  <Trash2 size={14} strokeWidth={1.75} aria-hidden />
                </IconButton>
              }
            />
          ))}
        </List>
      </Card>
      <fieldset
        aria-label="Add an MCP server"
        className="m-0 flex min-w-0 flex-col gap-3 border-0 p-0"
      >
        <div className="grid grid-cols-1 gap-3 @md:grid-cols-2">
          <div className="flex flex-col gap-1.5">
            <label htmlFor="mcp-name" className="text-body-sm text-ink-muted">
              Server name
            </label>
            <Input
              id="mcp-name"
              value={form.name}
              placeholder="acme"
              onChange={(event) => set("name", event.target.value)}
              aria-invalid={problem !== null && form.name.trim() !== ""}
              autoComplete="off"
              onKeyDown={onKeyDown}
              spellCheck={false}
            />
          </div>
          <div className="flex flex-col gap-1.5">
            <span className="text-body-sm text-ink-muted">Runs as</span>
            <SegmentedControl
              label="Transport"
              value={form.transport}
              onValueChange={(value) => set("transport", value)}
              options={TRANSPORTS}
            />
          </div>
        </div>
        {form.transport === "stdio" ? (
          <>
            <div className="grid grid-cols-1 gap-3 @md:grid-cols-2">
              <div className="flex flex-col gap-1.5">
                <label htmlFor="mcp-command" className="text-body-sm text-ink-muted">
                  Command
                </label>
                <Input
                  id="mcp-command"
                  value={form.command}
                  placeholder="npx"
                  onChange={(event) => set("command", event.target.value)}
                  autoComplete="off"
                  onKeyDown={onKeyDown}
                  spellCheck={false}
                />
              </div>
              <div className="flex flex-col gap-1.5">
                <label htmlFor="mcp-args" className="text-body-sm text-ink-muted">
                  Arguments
                </label>
                <Input
                  id="mcp-args"
                  value={form.args}
                  placeholder="-y @acme/mcp"
                  onChange={(event) => set("args", event.target.value)}
                  autoComplete="off"
                  onKeyDown={onKeyDown}
                  spellCheck={false}
                />
              </div>
            </div>
            <div className="flex flex-col gap-1.5">
              <label htmlFor="mcp-install" className="text-body-sm text-ink-muted">
                Install command
              </label>
              <Input
                id="mcp-install"
                value={form.install}
                placeholder="npm i -g @acme/mcp"
                onChange={(event) => set("install", event.target.value)}
                autoComplete="off"
                onKeyDown={onKeyDown}
                spellCheck={false}
              />
              <FieldHint>
                Runs once, when the sandbox of a project is made; never per run.
              </FieldHint>
            </div>
          </>
        ) : (
          <div className="flex flex-col gap-1.5">
            <label htmlFor="mcp-url" className="text-body-sm text-ink-muted">
              URL
            </label>
            <Input
              id="mcp-url"
              value={form.url}
              placeholder="https://docs.example.com/mcp"
              onChange={(event) => set("url", event.target.value)}
              autoComplete="off"
              onKeyDown={onKeyDown}
              spellCheck={false}
            />
          </div>
        )}
        <div className="grid grid-cols-1 gap-3 @md:grid-cols-2">
          <div className="flex flex-col gap-1.5">
            <label htmlFor="mcp-secrets" className="text-body-sm text-ink-muted">
              Secrets
            </label>
            <Input
              id="mcp-secrets"
              value={form.secrets}
              placeholder="ACME_TOKEN"
              onChange={(event) => set("secrets", event.target.value)}
              autoComplete="off"
              onKeyDown={onKeyDown}
              spellCheck={false}
            />
            <FieldHint>By name, separated by commas. Set them in Secrets.</FieldHint>
          </div>
          <div className="flex flex-col gap-1.5">
            <label htmlFor="mcp-tools" className="text-body-sm text-ink-muted">
              Allowed tools
            </label>
            <Input
              id="mcp-tools"
              value={form.tools}
              placeholder="search, read-page"
              onChange={(event) => set("tools", event.target.value)}
              autoComplete="off"
              onKeyDown={onKeyDown}
              spellCheck={false}
            />
            <FieldHint>Each tool by name; none listed allows none.</FieldHint>
          </div>
        </div>
        {problem === null ? null : <FieldError>{problem}</FieldError>}
        <div>
          <Button variant="secondary" size="sm" disabled={!ready} onClick={add}>
            Add server
          </Button>
        </div>
      </fieldset>
    </fieldset>
  );
}
