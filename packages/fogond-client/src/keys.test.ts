import { describe, expect, it } from "vitest";
import { keys } from "./keys.ts";
import { buildPath } from "./paths.ts";

describe("the workspaces' keys and paths", () => {
  it("keeps the lists of two workspaces apart under one prefix", () => {
    expect(keys.projects()).toEqual(["fogond", "projects"]);
    expect(keys.projects("acme")).toEqual(["fogond", "projects", "acme"]);
    expect(keys.projects("acme")).not.toEqual(keys.projects("default"));
    expect(keys.workspaces()).toEqual(["fogond", "workspaces"]);
  });

  it("names the workspace in the query of the projects and leaves it out when there is none", () => {
    expect(buildPath(["workspaces"])).toBe("/v1/workspaces");
    expect(buildPath(["projects"], { workspace: "acme" })).toBe("/v1/projects?workspace=acme");
    expect(buildPath(["projects"], { workspace: undefined })).toBe("/v1/projects");
  });
});

describe("the agents' keys", () => {
  it("keeps the agents of two workspaces apart under one prefix", () => {
    expect(keys.agents()).toEqual(["fogond", "agents"]);
    expect(keys.agents("acme")).toEqual(["fogond", "agents", "acme"]);
    expect(keys.agentTemplates("acme")).toEqual(["fogond", "agent-templates", "acme"]);
  });

  it("keeps the proposals of an agent apart from its fields and from another workspace's", () => {
    expect(keys.agentMemory("acme", "reviewer")).toEqual([
      "fogond",
      "agent-memory",
      "acme",
      "reviewer",
    ]);
    expect(keys.agentMemory("acme", "reviewer")).not.toEqual(
      keys.agentMemory("default", "reviewer"),
    );
    expect(buildPath(["agents", "reviewer", "memory", "proposals", "7", "approve"])).toBe(
      "/v1/agents/reviewer/memory/proposals/7/approve",
    );
  });

  it("builds the agent paths with the workspace in the query and the names encoded", () => {
    expect(buildPath(["agents"], { workspace: "acme" })).toBe("/v1/agents?workspace=acme");
    expect(buildPath(["agents", "reviewer"])).toBe("/v1/agents/reviewer");
    expect(buildPath(["projects", "demo", "agents", "reviewer"])).toBe(
      "/v1/projects/demo/agents/reviewer",
    );
  });
});
