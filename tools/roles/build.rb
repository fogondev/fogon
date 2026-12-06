#!/usr/bin/env ruby
# frozen_string_literal: true

# Builds the Claude Code configuration of every role from its ROLE.md header
# (Phase 1, D17). For each roles/<role>/ROLE.md it writes:
#
#   <out>/roles/<role>/policy.json            what guard.py enforces
#   <out>/roles/<role>/claude/settings.json   CLAUDE_CONFIG_DIR settings: deny rules + PreToolUse guard
#   <out>/guard/guard.py                      the shared guard
#
# Usage: ruby tools/roles/build.rb [--out build/agent-home] [--install-root /Users/fogon/.fogon]
#                                   [--stack-commands node,npm,npx]
#
# --stack-commands is the project's toolchain from its stack ADR; it is added to the
# roles whose ROLE.md sets `permissions.stack_commands: true` (Architect, Developer, DevOps).
#
# --install-root is where the files will live on the agent machine; settings.json
# points the hook there. Ruby because it is the only interpreter on macOS that ships
# a YAML parser in its standard library. Phase 2 replaces this with fogon-providers.

require 'fileutils'
require 'json'
require 'optparse'
require 'yaml'

ROOT = File.expand_path('../..', __dir__)

options = { out: File.join(ROOT, 'build', 'agent-home'), install_root: '/Users/fogon/.fogon', stack_commands: [] }
OptionParser.new do |o|
  o.on('--out DIR') { |v| options[:out] = File.expand_path(v) }
  o.on('--install-root DIR') { |v| options[:install_root] = v }
  o.on('--stack-commands LIST') { |v| options[:stack_commands] = v.split(',').map(&:strip).reject(&:empty?) }
end.parse!

def front_matter(path)
  text = File.read(path)
  match = text.match(/\A---\n(.*?)\n---\n/m) or abort("#{path}: missing YAML header")
  YAML.safe_load(match[1])
end

def deny_rules(perms, install_root)
  rules = [
    'Bash(sudo:*)',
    'Bash(gh pr merge:*)',
    'Bash(git push --force:*)',
    "Read(/#{install_root}/claude-oauth-token)",
    "Read(/#{install_root}/github-token)",
    'Read(~/.multica/**)',
    'Read(~/.ssh/**)'
  ]
  Array(perms['deny_write']).each do |glob|
    rules << "Edit(#{glob})" << "Write(#{glob})"
  end
  rules << 'WebFetch' << 'WebSearch' unless perms['network']
  rules
end

guard_dir = File.join(options[:out], 'guard')
FileUtils.mkdir_p(guard_dir)
FileUtils.cp(File.join(__dir__, 'guard.py'), File.join(guard_dir, 'guard.py'))

Dir[File.join(ROOT, 'roles', '*', 'ROLE.md')].sort.each do |role_file|
  meta = front_matter(role_file)
  role = meta.fetch('id')
  perms = meta.fetch('permissions')

  policy = {
    'role' => role,
    'write' => Array(perms['write']),
    'deny_write' => Array(perms['deny_write']),
    'commands' => Array(perms['commands']) + (perms['stack_commands'] ? options[:stack_commands] : []),
    'network' => perms.fetch('network', false)
  }

  # Claude Code blocks only on exit code 2: if the guard cannot even run, block anyway.
  hook = "/usr/bin/python3 #{options[:install_root]}/guard/guard.py " \
         "--policy #{options[:install_root]}/roles/#{role}/policy.json || exit 2"
  settings = {
    'permissions' => { 'deny' => deny_rules(perms, options[:install_root]) },
    'hooks' => {
      'PreToolUse' => [{ 'matcher' => '*', 'hooks' => [{ 'type' => 'command', 'command' => hook }] }]
    }
  }

  role_dir = File.join(options[:out], 'roles', role)
  FileUtils.mkdir_p(File.join(role_dir, 'claude'))
  File.write(File.join(role_dir, 'policy.json'), JSON.pretty_generate(policy) + "\n")
  File.write(File.join(role_dir, 'claude', 'settings.json'), JSON.pretty_generate(settings) + "\n")
  puts "built #{role}"
end
