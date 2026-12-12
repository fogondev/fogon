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
