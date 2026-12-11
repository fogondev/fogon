import { describe, expect, it } from "vitest";
import { groupPermissions } from "./permissions.ts";

describe("groupPermissions", () => {
  it("groups the rules by kind in a fixed order, each value without its prefix", () => {
    const groups = groupPermissions([
      { rule: "command: cargo", source: "stack_commands" },
      { rule: "write: src/**", source: "role" },
      { rule: "network: false", source: "role" },
      { rule: "deny_write: .github/**", source: "role" },
      { rule: "command: git", source: "role" },
      { rule: "multica: issue comment", source: "role" },
      { rule: "git_scope: workdir", source: "role" },
      { rule: "gh: pr view", source: "role" },
    ]);
    expect(groups.map((g) => [g.title, g.tone])).toEqual([
      ["Can write", "hot"],
      ["Cannot write", "neutral"],
      ["Commands allowed", "neutral"],
      ["Multica", "neutral"],
      ["GitHub", "neutral"],
      ["Network and git", "neutral"],
    ]);
    expect(groups[2]?.sources).toEqual([
      { source: "role", label: null, items: [{ value: "git", rule: "command: git" }] },
      {
        source: "stack_commands",
        label: "From stack commands",
        items: [{ value: "cargo", rule: "command: cargo" }],
      },
    ]);
    expect(groups[5]?.sources[0]?.items.map((i) => i.value)).toEqual([
      "network: off",
      "git scope: workdir",
    ]);
  });

  it("names a source other than the role's pack, and keeps a rule it does not know as it is", () => {
    const groups = groupPermissions([
      { rule: "write: docs/**", source: "factory" },
      { rule: "network: true", source: "role" },
      { rule: "sandbox", source: "role" },
    ]);
    expect(groups[0]?.sources[0]?.label).toBe("From factory.yaml");
    expect(groups[1]?.sources[0]?.items[0]?.value).toBe("network: on");
    expect(groups[2]).toMatchObject({
      title: "Other rules",
      sources: [{ items: [{ value: "sandbox", rule: "sandbox" }] }],
    });
  });

  it("has no groups without rules", () => {
    expect(groupPermissions([])).toEqual([]);
  });
});
