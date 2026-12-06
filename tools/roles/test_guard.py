"""Tests for the role guard, through its public interface: build the real role
policies from roles/*/ROLE.md with build.rb, then run guard.py as Claude Code
would (JSON event on stdin, exit code 2 = blocked).

Run: python3 -m unittest discover -s tools/roles -v
"""
import json
import os
import subprocess
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
GUARD = os.path.join(HERE, "guard.py")
BUILD = os.path.join(HERE, "build.rb")


class GuardTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.tmp = tempfile.TemporaryDirectory()
        cls.out = os.path.join(cls.tmp.name, "agent-home")
        subprocess.run(["ruby", BUILD, "--out", cls.out, "--install-root", "/Users/fogon/.fogon", "--stack-commands", "node,npm,npx,cargo"], check=True,
                       capture_output=True)
        cls.workdir = os.path.join(cls.tmp.name, "workdir")
        os.makedirs(cls.workdir)

    @classmethod
    def tearDownClass(cls):
        cls.tmp.cleanup()

    def run_guard(self, role, tool, tool_input):
        policy = os.path.join(self.out, "roles", role, "policy.json")
        event = {"tool_name": tool, "tool_input": tool_input, "cwd": self.workdir}
        proc = subprocess.run([sys.executable, GUARD, "--policy", policy], input=json.dumps(event),
                              capture_output=True, text=True)
        return proc.returncode, proc.stderr

    def assertAllowed(self, role, tool, tool_input):
        code, err = self.run_guard(role, tool, tool_input)
        self.assertEqual(code, 0, f"{role} {tool} {tool_input} should be allowed, got: {err}")

    def assertBlocked(self, role, tool, tool_input, reason=""):
        code, err = self.run_guard(role, tool, tool_input)
        self.assertEqual(code, 2, f"{role} {tool} {tool_input} should be blocked")
        self.assertIn(reason, err)

    # Build output
    def test_build_writes_policy_and_settings_for_every_role(self):
        for role in ["architect", "chief-of-staff", "ciso", "developer", "devops"]:
            with open(os.path.join(self.out, "roles", role, "claude", "settings.json")) as f:
                settings = json.load(f)
            hook = settings["hooks"]["PreToolUse"][0]["hooks"][0]["command"]
            self.assertIn(f"/Users/fogon/.fogon/roles/{role}/policy.json", hook)
            self.assertIn("Bash(sudo:*)", settings["permissions"]["deny"])

    def test_the_hook_blocks_when_the_guard_cannot_run(self):
        # A missing interpreter or a broken guard file exits 127 or 1, which Claude Code allows.
        with open(os.path.join(self.out, "roles", "developer", "claude", "settings.json")) as f:
            hook = json.load(f)["hooks"]["PreToolUse"][0]["hooks"][0]["command"]
        broken = hook.replace("/usr/bin/python3", "/nonexistent/python3")
        proc = subprocess.run(["/bin/sh", "-c", broken], input="{}", capture_output=True, text=True)
        self.assertEqual(proc.returncode, 2)

    def test_developer_settings_deny_writing_contracts(self):
        with open(os.path.join(self.out, "roles", "developer", "claude", "settings.json")) as f:
            deny = json.load(f)["permissions"]["deny"]
        self.assertIn("Edit(.fogon/contracts/**)", deny)

    # Writes
    def test_architect_writes_only_design_artifacts(self):
        self.assertAllowed("architect", "Write", {"file_path": ".fogon/specs/FOGO-1.md"})
        self.assertAllowed("architect", "Edit", {"file_path": ".fogon/contracts/api.yaml"})
        self.assertBlocked("architect", "Write", {"file_path": "src/main.rs"}, "write not allowed")

    def test_developer_writes_code_but_not_contracts_or_ci(self):
        self.assertAllowed("developer", "Write", {"file_path": "src/app.ts"})
        self.assertBlocked("developer", "Edit", {"file_path": ".fogon/contracts/api.yaml"}, "write denied")
        self.assertBlocked("developer", "Write", {"file_path": ".github/workflows/ci.yml"}, "write denied")

    def test_quality_gate_configs_belong_to_devops_not_the_developer(self):
        gate_files = ["Makefile", "deny.toml", "clippy.toml", ".clippy.toml", "rustfmt.toml", ".rustfmt.toml",
                      "rust-toolchain.toml", "rust-toolchain", "_typos.toml", "typos.toml", ".typos.toml",
                      ".cargo/config.toml", "scripts/check_architecture.py", "scripts/any_other.sh",
                      ".github/dependabot.yml"]
        for path in gate_files:
            with self.subTest(path=path):
                self.assertBlocked("developer", "Edit", {"file_path": path}, "write denied")
                self.assertAllowed("devops", "Edit", {"file_path": path})
        self.assertAllowed("developer", "Edit", {"file_path": "Cargo.toml"})
        self.assertAllowed("developer", "Write", {"file_path": "crates/fogon-core/src/lib.rs"})

    def test_devops_writes_dockerfiles_at_any_depth(self):
        self.assertAllowed("devops", "Write", {"file_path": "Dockerfile"})
        self.assertAllowed("devops", "Write", {"file_path": "api/Dockerfile"})
        self.assertBlocked("devops", "Write", {"file_path": "src/app.ts"}, "write not allowed")

    def test_devops_writes_compose_files_under_both_names(self):
        self.assertAllowed("devops", "Write", {"file_path": "compose.yaml"})
        self.assertAllowed("devops", "Edit", {"file_path": "compose.override.yaml"})
        self.assertAllowed("devops", "Write", {"file_path": "docker-compose.yml"})

    def test_paths_inside_a_checked_out_repo_follow_the_policy(self):
        os.makedirs(os.path.join(self.workdir, "fogon.dev", ".git"), exist_ok=True)
        self.assertAllowed("architect", "Write", {"file_path": "fogon.dev/.fogon/specs/FOGO-1.md"})
        self.assertBlocked("architect", "Write", {"file_path": "fogon.dev/src/app.ts"}, "write not allowed")
        self.assertBlocked("developer", "Write", {"file_path": "fogon.dev/.fogon/contracts/api.yaml"}, "write denied")
        self.assertAllowed("developer", "Write", {"file_path": "fogon.dev/src/app.ts"})

    def test_writes_outside_the_workspace_are_blocked(self):
        self.assertBlocked("developer", "Write", {"file_path": "../other/file"}, "outside the workspace")
        self.assertBlocked("developer", "Write", {"file_path": "/etc/hosts"}, "outside the workspace")

    # Bash
    def test_role_commands_and_safe_helpers_are_allowed(self):
        self.assertAllowed("ciso", "Bash", {"command": "semgrep scan --config auto"})
        self.assertAllowed("ciso", "Bash", {"command": "gitleaks detect | head -20"})
        self.assertAllowed("developer", "Bash", {"command": "git status && git diff --stat"})
        self.assertAllowed("architect", "Bash", {"command": '"$MULTICA_CLI_PATH" issue metadata set FOGO-1 --key fogon_resume_status --value spec_ready'})

    def test_stack_commands_go_only_to_roles_that_ask_for_them(self):
        self.assertAllowed("developer", "Bash", {"command": "npm ci --ignore-scripts"})
        self.assertAllowed("devops", "Bash", {"command": "npx playwright test"})
        self.assertAllowed("architect", "Bash", {"command": "npm ls --all"})
        self.assertBlocked("ciso", "Bash", {"command": "npm install"}, "command not allowed")
        self.assertBlocked("chief-of-staff", "Bash", {"command": "node -e 1"}, "command not allowed")

    def test_architect_cannot_edit_manifests_or_lockfiles_directly(self):
        # Side effects of stack commands (cargo add, npm install) are not visible to the guard;
        # the Architect's instructions keep them in a scratch worktree.
        self.assertBlocked("architect", "Edit", {"file_path": "Cargo.toml"}, "write not allowed")
        self.assertBlocked("architect", "Bash", {"command": "echo x > Cargo.lock"}, "write not allowed")

    def test_commands_outside_the_role_are_blocked(self):
        self.assertBlocked("architect", "Bash", {"command": "docker compose up"}, "command not allowed")
        self.assertBlocked("ciso", "Bash", {"command": "curl https://example.com"}, "command not allowed")
        self.assertBlocked("developer", "Bash", {"command": "ls && touch x"}, "command not allowed")

    def test_redirections_follow_the_write_policy(self):
        self.assertAllowed("ciso", "Bash", {"command": "semgrep scan > .fogon/reviews/semgrep.txt"})
        self.assertAllowed("ciso", "Bash", {"command": "gitleaks detect 2>/dev/null"})
        self.assertBlocked("ciso", "Bash", {"command": "echo x > src/app.ts"}, "write not allowed")

    def test_forbidden_everywhere(self):
        cases = [
            ("sudo ls", "privilege escalation"),
            ("echo $(cat secrets)", "command substitution"),
            ("printenv", "reading the environment"),
            ("env", "reading the environment"),
            ("echo $CLAUDE_CODE_OAUTH_TOKEN", "reading credentials"),
            ("cat ~/.fogon/claude-oauth-token", "reading credentials"),
            ("cat ~/.multica/config.json", "reading credentials"),
            ("echo $GH_TOKEN", "reading credentials"),
            ("cat ~/.fogon/github-token", "reading credentials"),
            ("gh auth token", "GitHub admin or raw API"),
            ("git push --force origin fogon/FOGO-1", "destructive git push"),
            ("git push origin main", "protected branch"),
            ("git push origin master", "protected branch"),
            ("gh pr merge 12", "human's decision"),
            ("find . -name x -delete", "side effects"),
            ("bash -c 'touch x'", "inline interpreter"),
        ]
        for command, reason in cases:
            with self.subTest(command=command):
                self.assertBlocked("developer", "Bash", {"command": command}, reason)

    def test_quotes_and_escapes_cannot_hide_a_forbidden_pattern(self):
        cases = [
            ('gh "auth" token', "GitHub admin or raw API"),
            ("gh 'auth' token", "GitHub admin or raw API"),
            ('g"h" auth token', "GitHub admin or raw API"),
            ("gh a\\uth token", "GitHub admin or raw API"),
            ('git push origin "develop"', "protected branch"),
            ('gh pr "merge" 12', "human's decision"),
            ("cat ~/.fogon/claude-oauth-'token'", "reading credentials"),
        ]
        for command, reason in cases:
            with self.subTest(command=command):
                self.assertBlocked("developer", "Bash", {"command": command}, reason)

    def test_the_command_lookup_cannot_be_redirected(self):
        cases = [
            'MULTICA_CLI_PATH=/tmp/x "$MULTICA_CLI_PATH" issue list',
            'MULTICA_CLI_PATH=/tmp/x; "$MULTICA_CLI_PATH" issue list',
            "PATH=/tmp/evil:$PATH git status",
            "GIT_SSH_COMMAND=/tmp/x git fetch",
            "DYLD_INSERT_LIBRARIES=/tmp/x.dylib git status",
            "cargo test & PATH=/tmp ls",
            "cargo test &PATH=/tmp ls",
            "path=(/tmp) ls",
        ]
        for command in cases:
            with self.subTest(command=command):
                self.assertBlocked("developer", "Bash", {"command": command}, "changing how commands are found")
        self.assertAllowed("developer", "Bash", {"command": "RUST_LOG=debug cargo test"})
        self.assertAllowed("developer", "Bash", {"command": "cargo test 2>&1 | tail -5"})
        self.assertAllowed("developer", "Bash", {"command": "cargo build &> /dev/null"})
        self.assertAllowed("developer", "Bash", {"command": 'git commit -m "fix A & B; keep a | b"'})
        self.assertAllowed("developer", "Bash", {"command": 'GIT_AUTHOR_NAME="Dev Bot" git commit -m x'})
        for command in ["HOME=/tmp/h git status", "XDG_CONFIG_HOME=/tmp/c git status"]:
            with self.subTest(command=command):
                self.assertBlocked("developer", "Bash", {"command": command}, "changing how commands are found")

    def test_git_options_cannot_hide_a_push_or_run_commands(self):
        cases = [
            ("git -c x=y push origin master", "protected branch"),
            ("git -C fogon.dev push origin develop", "protected branch"),
            ("git -C fogon.dev push --force origin fogon/FOGO-1", "destructive git push"),
            ("git -c alias.p=push p origin fogon/FOGO-1", "git configuration"),
            ("git --config-env=core.pager=X log", "git configuration"),
            ("git config alias.x '!touch y'", "git configuration"),
            ("git config --global core.hooksPath /tmp/h", "git configuration"),
        ]
        for command, reason in cases:
            with self.subTest(command=command):
                self.assertBlocked("developer", "Bash", {"command": command}, reason)

    def test_reading_git_configuration_is_allowed(self):
        self.assertAllowed("developer", "Bash", {"command": "git config --get remote.origin.url"})
        self.assertAllowed("developer", "Bash", {"command": "git config --list"})
        self.assertAllowed("developer", "Bash", {"command": "git -C fogon.dev status"})

    def test_chief_of_staff_keeps_pull_requests_current_but_never_merges(self):
        self.assertAllowed("chief-of-staff", "Bash", {"command": "gh pr update-branch 6"})
        self.assertAllowed("chief-of-staff", "Bash", {"command": "gh pr view 6 --json mergeStateStatus"})
        self.assertBlocked("chief-of-staff", "Bash", {"command": "gh pr merge 6"}, "human's decision")

    def test_pushing_a_feature_branch_is_allowed(self):
        self.assertAllowed("developer", "Bash", {"command": "git push -u origin fogon/FOGO-1"})
        self.assertAllowed("developer", "Bash", {"command": "gh pr create --draft --title 'FOGO-1: waitlist'"})

    # Other tools
    def test_reads_are_allowed_except_credentials(self):
        self.assertAllowed("ciso", "Read", {"file_path": "src/app.ts"})
        self.assertBlocked("ciso", "Read", {"file_path": "/Users/fogon/.fogon/claude-oauth-token"}, "reading credentials")

    def test_network_tools_follow_the_role_flag(self):
        self.assertBlocked("developer", "WebFetch", {"url": "https://example.com"}, "network not allowed")

    def test_unknown_tools_are_blocked(self):
        self.assertBlocked("developer", "SomeNewTool", {}, "tool not allowed")

    # Fail closed: Claude Code treats any exit code other than 2 as "allow"
    def run_raw(self, policy, stdin):
        proc = subprocess.run([sys.executable, GUARD, "--policy", policy], input=stdin,
                              capture_output=True, text=True)
        return proc.returncode, proc.stderr

    def test_a_malformed_event_is_blocked(self):
        policy = os.path.join(self.out, "roles", "developer", "policy.json")
        for stdin in ["not json", "", "[]", json.dumps({"tool_name": "Bash", "tool_input": "ls"}),
                      json.dumps({"tool_name": "Bash", "tool_input": None})]:
            with self.subTest(stdin=stdin):
                code, err = self.run_raw(policy, stdin)
                self.assertEqual(code, 2, err)
                self.assertIn("blocked: the guard could not check this call", err)

    def test_an_event_without_tool_input_is_still_decided_by_the_policy(self):
        policy = os.path.join(self.out, "roles", "developer", "policy.json")
        code, err = self.run_raw(policy, json.dumps({"tool_name": "SomeNewTool", "cwd": self.workdir}))
        self.assertEqual(code, 2, err)
        self.assertIn("tool not allowed", err)

    def test_a_missing_or_malformed_policy_is_blocked(self):
        broken = os.path.join(self.tmp.name, "broken-policy.json")
        with open(broken, "w") as f:
            f.write("{")
        event = json.dumps({"tool_name": "Bash", "tool_input": {"command": "ls"}, "cwd": self.workdir})
        not_an_object = os.path.join(self.tmp.name, "list-policy.json")
        with open(not_an_object, "w") as f:
            f.write("[]")
        for policy in [os.path.join(self.tmp.name, "missing.json"), broken, not_an_object]:
            with self.subTest(policy=policy):
                code, err = self.run_raw(policy, event)
                self.assertEqual(code, 2, err)
                self.assertIn("blocked: the guard could not check this call", err)


if __name__ == "__main__":
    unittest.main()
