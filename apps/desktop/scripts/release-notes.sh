#!/usr/bin/env bash
# Prints a release's entry of CHANGELOG.md (its New and Fixed lists) for the text of the GitHub
# release, and fails when there is none. A pre-release (1.2.0-beta.1) takes the entry of the release
# it leads to, which may still be Unreleased.
#   bash scripts/release-notes.sh 1.2.0 [CHANGELOG.md]
set -euo pipefail
version="${1:?usage: release-notes.sh VERSION [CHANGELOG.md]}"
file="${2:-$(cd "$(dirname "$0")/../../.." && pwd)/CHANGELOG.md}"
version="${version#v}"
version="${version%%+*}"
base="${version%%-*}"
pre=0
[ "$base" = "$version" ] || pre=1

awk -v base="$base" -v pre="$pre" '
  function stop(why) { print "release-notes: " why > "/dev/stderr"; exit 1 }
  { sub(/\r$/, "") }
  /^## / { inside = ($2 == base); if (inside) { found = 1; date = $4 }; next }
  inside { body = body $0 "\n"; if (/^- /) lines++ }
  END {
    if (!found) stop("CHANGELOG.md has no entry for " base)
    if (date !~ /^[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]$/ && !(pre == 1 && date == "Unreleased"))
      stop("the entry for " base " is not dated (" date ")")
    if (!lines) stop("the entry for " base " is empty")
    sub(/^\n+/, "", body)
    sub(/\n+$/, "", body)
    print body
  }
' "$file"
