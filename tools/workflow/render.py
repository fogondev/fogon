#!/usr/bin/env python3
"""Renders templates/workflow/brigade.json into the steps file `multica workflow create` expects.

Usage: render.py <agents-file> <project> <project-repo-url> <memory-repo-url> [<human-language>] > steps.json
<agents-file> has one "<role-id> <agent-uuid>" pair per line.
"""
import json
import os
import sys

agents_file, project, project_repo, memory_repo = sys.argv[1:5]
# D45: the human's preferred language; without it, the language the human writes in.
human_language = sys.argv[5] if len(sys.argv) > 5 else "the language the human writes in"
agents = dict(line.split() for line in open(agents_file) if line.strip())
template = json.load(open(os.path.join(os.path.dirname(__file__), "..", "..", "templates", "workflow", "brigade.json")))
preamble = template["preamble"].format(project=project, project_repo=project_repo, memory_repo=memory_repo, human_language=human_language)

steps = []
for step in template["steps"]:
    out = {"status_key": step["status_key"]}
    if "handler" in step:
        out["handler"] = {"type": "agent", "id": agents[step["handler"]]}
        out["instructions"] = preamble + "\n\n" + step["instructions"]
    for key in ("next_status_key", "back_status_key"):
        if key in step:
            out[key] = step[key]
    steps.append(out)
json.dump(steps, sys.stdout, indent=2)
