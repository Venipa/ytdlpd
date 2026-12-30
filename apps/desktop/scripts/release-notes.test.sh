#!/usr/bin/env bash
# Checks release-notes.sh against a small changelog and the repo's own.
#   bash scripts/release-notes.test.sh
set -u
here="$(cd "$(dirname "$0")" && pwd)"
log="$(mktemp)"
trap 'rm -f "$log"' EXIT
printf '%s\n' '## 1.3.0 - Unreleased' '' '### New' '' '- Soon.' '' '## 1.2.0 - 2027-01-04' '' '### New' '' '- A.' '' '### Fixed' '' '- B.' '' '## 1.1.0 - 2026-12-08' >"$log"
failed=0

# expect <exit status> <output> <version> [changelog]
expect() {
  out="$(bash "$here/release-notes.sh" "$3" "${4:-$log}" 2>/dev/null)"
  status=$?
  if [ "$status" != "$1" ] || [ "$out" != "$2" ]; then
    echo "FAIL release-notes.sh $3: exit $status (wanted $1), printed: $out"
    failed=1
  fi
}

entry=$'### New\n\n- A.\n\n### Fixed\n\n- B.'
expect 0 "$entry" 1.2.0
expect 0 "$entry" v1.2.0
expect 0 "$entry" 1.2.0+build.5
# a pre-release takes its release's entry, dated or not
expect 0 "$entry" 1.2.0-beta.1
expect 0 $'### New\n\n- Soon.' 1.3.0-beta.1
expect 1 "" 1.3.0       # not dated yet
expect 1 "" 1.4.0       # no entry
expect 1 "" 1.4.0-rc.1
expect 1 "" 1.1.0       # an entry with nothing in it
expect 1 "" 1.2         # not the 1.2.0 entry
# the repo's changelog, found without naming it
if ! bash "$here/release-notes.sh" 1.1.1 >/dev/null; then
  echo "FAIL release-notes.sh 1.1.1 on the repo's CHANGELOG.md"
  failed=1
fi

# the draft's text: the entry, then the commits since the last release
repo="$(mktemp -d)"
trap 'rm -rf "$log" "$repo"' EXIT
g() { git -C "$repo" -c user.name=t -c user.email=t@example.com -c commit.gpgsign=false -c tag.gpgsign=false "$@"; }
c() { g commit -q --allow-empty -m "$1"; }
g init -q
c 'feat: the first one'; g tag v1.1.0
c 'feat(app): sheets rise'; c 'chore: tidy'; g tag v1.2.0-beta.1
c 'fix(engine)!: no <b> & no @someone'; c 'docs: a page'; c 'CONTRACT: rows lose a field'; c 'test: more'; c 'build: version 1.2.0'; g tag v1.2.0
c 'chore: only this'; g tag v1.2.1

# expect_draft <output> <tag>
expect_draft() {
  out="$(cd "$repo" && bash "$here/release-draft.sh" "$2" "$log" 2>&1 | sed -E 's/ \([0-9a-f]{7,}\)$//')"
  if [ "$out" != "$1" ]; then
    echo "FAIL release-draft.sh $2 printed:"; echo "$out"
    failed=1
  fi
}
printf '%s\n' '' '## 1.2.1 - 2027-01-05' '' '### Fixed' '' '- C.' >>"$log"
zw=$'\xe2\x80\x8b'
fixes=$'### Fixes\n\n- **engine:** no &lt;b> &amp; no @'"$zw"$'someone\n\n### Other\n\n- rows lose a field\n- a page'
open=$'<details>\n<summary>Every change</summary>\n\n'
# a release lists everything since the last release, betas included
expect_draft "$entry"$'\n\n'"$open"$'### Features\n\n- **app:** sheets rise\n\n'"$fixes"$'\n\n</details>' v1.2.0
# a pre-release starts at the tag before it
expect_draft "$entry"$'\n\n'"$open"$'### Features\n\n- **app:** sheets rise\n\n</details>' v1.2.0-beta.1
# nothing a reader needs: the entry alone
expect_draft $'### Fixed\n\n- C.' v1.2.1
if (cd "$repo" && bash "$here/release-draft.sh" v1.1.0 "$log") >/dev/null 2>&1; then
  echo "FAIL release-draft.sh made a draft without an entry"
  failed=1
fi

[ "$failed" = 0 ] && echo "release-notes.sh, release-draft.sh: ok"
exit "$failed"
