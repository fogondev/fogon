import { permissionSourceLabel, type TagTone } from "@fogon/ui";

/** One rule of a station's generated policy, as fogond serves it. */
export interface PermissionRule {
  rule: string;
  source: string;
}

/** A rule as a tag: its value without the kind's prefix, and the whole rule (its title). */
export interface PermissionItem {
  value: string;
  rule: string;
}

/** The rules of one group that come from one place; `label` is `null` for the role's own pack. */
export interface PermissionSource {
  source: string;
  label: string | null;
  items: PermissionItem[];
}

/** One kind of rule ("Can write"), its tags' tone, and its rules by where they come from. */
export interface PermissionGroup {
  key: string;
  title: string;
  tone: TagTone;
  sources: PermissionSource[];
}

/** The kinds, in the order the profile shows them; `kinds` are the rules' prefixes (`write: src/**`). */
const GROUPS: readonly { key: string; title: string; tone: TagTone; kinds: readonly string[] }[] = [
  // What the station can write is the hot part of its policy: the fire's tint, as in Andrew's design.
  { key: "write", title: "Can write", tone: "hot", kinds: ["write"] },
  { key: "deny_write", title: "Cannot write", tone: "neutral", kinds: ["deny_write"] },
  { key: "command", title: "Commands allowed", tone: "neutral", kinds: ["command"] },
  { key: "multica", title: "Multica", tone: "neutral", kinds: ["multica"] },
  { key: "gh", title: "GitHub", tone: "neutral", kinds: ["gh"] },
  { key: "scope", title: "Network and git", tone: "neutral", kinds: ["network", "git_scope"] },
];

const OTHER = { key: "other", title: "Other rules", tone: "neutral" as TagTone };

/** "From stack commands", "From factory.yaml": where an added rule comes from, inside a sentence. */
function fromLabel(source: string): string {
  const label = permissionSourceLabel(source);
  return `From ${label.charAt(0).toLowerCase()}${label.slice(1)}`;
}

/** Splits `kind: value`; a rule without a kind is its own value. */
function split(rule: string): { kind: string | null; value: string } {
  const at = rule.indexOf(": ");
  return at === -1
    ? { kind: null, value: rule }
    : { kind: rule.slice(0, at), value: rule.slice(at + 2) };
}

/** The tag's text: the value alone, except the switches, which say what they switch. */
function tagValue(kind: string, value: string): string {
  if (kind === "network") {
    return value === "true"
      ? "network: on"
      : value === "false"
        ? "network: off"
        : `network: ${value}`;
  }
  if (kind === "git_scope") {
    return `git scope: ${value}`;
  }
  return value;
}

/**
 * The station's permissions as the profile shows them: grouped by kind in a fixed order, each group's rules split
 * by where they come from (the role's pack first, then the stack's commands or `factory.yaml`, named), in fogond's
 * order inside each. A rule of a kind this build does not know stays whole under "Other rules".
 */
export function groupPermissions(rules: readonly PermissionRule[]): PermissionGroup[] {
  const groups = new Map<string, PermissionGroup>();
  const order = [...GROUPS.map((g) => g.key), OTHER.key];
  for (const { rule, source } of rules) {
    const { kind, value } = split(rule);
    const known = GROUPS.find((g) => kind !== null && g.kinds.includes(kind));
    const shape = known ?? OTHER;
    const item: PermissionItem = {
      value: known === undefined || kind === null ? rule : tagValue(kind, value),
      rule,
    };
    let group = groups.get(shape.key);
    if (group === undefined) {
      group = { key: shape.key, title: shape.title, tone: shape.tone, sources: [] };
      groups.set(shape.key, group);
    }
    let from = group.sources.find((s) => s.source === source);
    if (from === undefined) {
      from = {
        source,
        label: source === "role" ? null : fromLabel(source),
        items: [],
      };
      group.sources.push(from);
    }
    from.items.push(item);
  }
  return order.flatMap((key) => {
    const group = groups.get(key);
    if (group === undefined) {
      return [];
    }
    // The role's own rules first; the additions after them, each under its name.
    group.sources.sort((a, b) => Number(a.source !== "role") - Number(b.source !== "role"));
    return [group];
  });
}
