#!/usr/bin/env bash
# Prints the text of the draft release for a tag: its CHANGELOG.md entry, then the commits since the
# last release, folded up. GitHub's own generated notes list pull requests only, and there are none.
# Needs the full history with its tags.
#   bash scripts/release-draft.sh v1.2.0 [CHANGELOG.md]
set -euo pipefail
tag="${1:?usage: release-draft.sh TAG [CHANGELOG.md]}"
here="$(cd "$(dirname "$0")" && pwd)"
notes="$(bash "$here/release-notes.sh" "$tag" ${2:+"$2"})"
printf '%s\n' "$notes"

# a release counts from the last release, a pre-release from whatever tag came before it
skip=()
[[ "$tag" == *-* ]] || skip=(--exclude '*-*')
from="$(git describe --tags --abbrev=0 --match 'v[0-9]*' ${skip[@]+"${skip[@]}"} "$tag^" 2>/dev/null || true)"

# Conventional Commits, newest first: `fix(engine): text` becomes `- **engine:** text (hash)`.
# The zero-width space keeps a name with @ from notifying that person.
git log --no-merges --format='%s (%h)' "${from:+$from..}$tag" | awk -v zw=$'\xe2\x80\x8b' '
  {
    if (!match($0, /^[A-Za-z]+(\([^)]*\))?!?: /)) { type = ""; head = ""; text = $0 }
    else {
      head = substr($0, 1, RLENGTH); text = substr($0, RLENGTH + 1)
      type = head; sub(/[^A-Za-z].*/, "", type)
    }
    if (type ~ /^(build|chore|ci|refactor|style|test)$/) next
    gsub(/&/, "\\&amp;", text); gsub(/</, "\\&lt;", text); gsub(/@/, "@" zw, text)
    if (match(head, /\([^)]*\)/)) text = "**" substr(head, RSTART + 1, RLENGTH - 2) ":** " text
    to = type == "feat" ? 1 : (type == "fix" || type == "perf") ? 2 : 3
    list[to] = list[to] "- " text "\n"
    any = 1
  }
  END {
    if (!any) exit
    split("Features Fixes Other", name, " ")
    print "\n<details>\n<summary>Every change</summary>"
    for (i = 1; i <= 3; i++) if (list[i] != "") printf "\n### %s\n\n%s", name[i], list[i]
    print "\n</details>"
  }
'
