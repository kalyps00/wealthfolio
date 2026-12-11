#!/usr/bin/env bash
set -uo pipefail

# Antigravity PostToolUse hook: auto-format edited Rust / web files.
# Working directory is .agents/ (the directory containing hooks.json).
export PATH="$HOME/.cargo/bin:$HOME/.local/bin:$HOME/.local/share/pnpm:/usr/local/bin:$PATH"

REPO_ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
PAYLOAD="$(cat)"

finish() {
  printf '{}\n'
  exit 0
}

# Skip formatting if jq is missing or the tool call itself failed.
command -v jq >/dev/null 2>&1 || finish
TOOL_ERROR="$(printf '%s' "$PAYLOAD" | jq -r '.error // empty' 2>/dev/null || true)"
[[ -n "$TOOL_ERROR" ]] && finish

FILE_PATH="$(printf '%s' "$PAYLOAD" | jq -r '.toolCall.args.Path // .toolCall.args.TargetFile // empty' 2>/dev/null || true)"
[[ -z "$FILE_PATH" || ! -f "$FILE_PATH" ]] && finish

# Only touch files inside this repository.
case "$FILE_PATH" in
  "$REPO_ROOT"/*) ;;
  *) finish ;;
esac

if [[ "$FILE_PATH" == *.rs ]]; then
  if command -v rustfmt >/dev/null 2>&1; then
    rustfmt --edition 2021 "$FILE_PATH" >/dev/null 2>&1 || true
  fi
elif [[ "$FILE_PATH" =~ \.(ts|tsx|js|jsx|css|md)$ ]]; then
  if [[ -x "$REPO_ROOT/node_modules/.bin/oxfmt" ]]; then
    (cd "$REPO_ROOT" && ./node_modules/.bin/oxfmt --write "$FILE_PATH") >/dev/null 2>&1 || true
  elif command -v pnpm >/dev/null 2>&1; then
    (cd "$REPO_ROOT" && pnpm exec oxfmt --write "$FILE_PATH") >/dev/null 2>&1 || true
  fi
fi

finish
