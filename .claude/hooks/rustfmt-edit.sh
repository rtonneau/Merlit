#!/usr/bin/env bash
# PostToolUse hook (Edit|Write|MultiEdit): runs rustfmt on the .rs file Claude just edited,
# so formatting never needs its own turn. Reads the hook JSON on stdin. Never fails the
# tool call: a file that doesn't parse yet is left alone (rustfmt's error goes nowhere).

input=$(cat)
# Pull "file_path":"..." out of the JSON without jq (not always installed, e.g. Git Bash).
file=$(printf '%s' "$input" | sed -n 's/.*"file_path"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' | head -n1)
file=${file//\\\\/\\}
case "$file" in
  *.rs) [ -f "$file" ] && rustfmt --edition 2021 "$file" >/dev/null 2>&1 ;;
esac
exit 0
