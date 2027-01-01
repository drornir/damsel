#!/usr/bin/env python3
"""Claude Code PreToolUse hook: before a pull request is opened, ask whether the
change belongs in one that is already open.

The first attempt is blocked and lists the open PRs. Running the same call again
goes through. If the open PRs can't be listed, the call is let through.
"""

import hashlib
import json
import pathlib
import re
import subprocess
import sys
import tempfile


def opens_pr(command):
    if re.search(r"\bgh\s+pr\s+(create|new)\b", command):
        return True
    api = re.search(r"\bgh\s+api\b(.*)", command, re.DOTALL)
    if not api:
        return False
    args = api.group(1)
    # The collection itself, not pulls/<number>/...
    if not re.search(r"\brepos/[^/\s]+/[^/\s]+/pulls(?![\w/])", args):
        return False
    method = re.search(r"(?:\s-X\s*|\s--method[\s=])['\"]?([A-Za-z]+)", args)
    if method:
        return method.group(1).upper() == "POST"
    # With no method given, gh sends a POST when there are fields or a body.
    return bool(re.search(r"\s(-f|-F|--field|--raw-field|--input)\b", args))


def main():
    event = json.load(sys.stdin)
    tool_input = event.get("tool_input", {})
    if event.get("tool_name") == "Bash" and not opens_pr(tool_input.get("command", "")):
        return 0

    key = json.dumps([event.get("session_id"), tool_input], sort_keys=True)
    digest = hashlib.sha256(key.encode()).hexdigest()
    asked = pathlib.Path(tempfile.gettempdir()) / f"damsel-open-prs-{digest}"
    if asked.exists():
        asked.unlink()
        return 0

    try:
        listing = subprocess.run(
            [
                "gh", "api", "repos/{owner}/{repo}/pulls?per_page=30",
                "--jq", '.[] | "#\\(.number) \\(.title) (branch \\(.head.ref))"',
            ],
            cwd=event.get("cwd"),
            capture_output=True,
            text=True,
            timeout=20,
            check=True,
        ).stdout.strip()
    except (OSError, subprocess.SubprocessError):
        return 0
    if not listing:
        return 0

    asked.touch()
    print(
        "Nothing in this call ran. These pull requests are already open:\n\n"
        f"{listing}\n\n"
        "Does your change belong in one of them? If so, add it there. "
        "If it needs its own pull request, run the same call again.",
        file=sys.stderr,
    )
    return 2


if __name__ == "__main__":
    sys.exit(main())
