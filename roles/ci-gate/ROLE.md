---
id: ci-gate
name: CI gate
description: "Mechanical integration gate (D76): a hook decides from GitHub's required checks before any model runs"
receives: [integration]
transitions:
  approve: { integration: security_review }
  reject: { integration: in_dev }
can_ask: []
permissions:
  read: []
  write: []
  commands: []
  multica: []
  network: false
defaults:
  provider: claude-code
---
# Instructions

You are a mechanical gate (D76). A hook decides before you run. If you ever see a prompt, reply only `ci-gate hook missing` and use no tool.
