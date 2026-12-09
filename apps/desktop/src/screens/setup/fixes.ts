/** A missing piece and the one command that fixes it. Commands are constants of the app, never daemon text. */
export interface Fix {
  label: string;
  command: string;
}

/** What `fixFor` needs to know about a piece. */
export type FixState =
  | { installed: boolean; signedIn: boolean | null }
  | { setupMode: boolean; tokenStored: boolean };

const INSTALL: Record<string, Fix> = {
  claude: { label: "Install Claude Code", command: "npm install -g @anthropic-ai/claude-code" },
  codex: { label: "Install Codex", command: "npm install -g @openai/codex" },
  gemini: { label: "Install Gemini CLI", command: "npm install -g @google/gemini-cli" },
  gh: { label: "Install the GitHub CLI", command: "brew install gh" },
};

const SIGN_IN: Record<string, Fix> = {
  claude: { label: "Sign in to Claude Code", command: "claude login" },
  codex: { label: "Sign in to Codex", command: "codex login" },
  gh: { label: "Sign in to GitHub", command: "gh auth login" },
};

/** The fix for a tool (`claude`, `codex`, `gemini`, `gh`) or the orchestrator, or `undefined` when none applies. */
export function fixFor(item: string, state: FixState): Fix | undefined {
  if ("setupMode" in state) {
    if (item !== "orchestrator") {
      return undefined;
    }
    if (state.setupMode) {
      return { label: "Set up the kitchen, then restart `fogond`", command: "fogon init" };
    }
    return state.tokenStored
      ? undefined
      : { label: "Store the Multica token", command: "fogon login" };
  }
  if (item === "orchestrator") {
    return undefined;
  }
  if (!state.installed) {
    return INSTALL[item];
  }
  return state.signedIn === false ? SIGN_IN[item] : undefined;
}
