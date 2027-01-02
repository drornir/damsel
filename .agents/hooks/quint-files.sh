#!/bin/sh
# Claude Code PreToolUse hook: reminds the agent where our Quint files go.
grep -q '\.quint/' || exit 0
echo '{"hookSpecificOutput": {"hookEventName": "PreToolUse", "additionalContext": "In this repo, Quint files go in tests/tla/<topic>/ and not in .quint/. See the quint-models skill."}}'
