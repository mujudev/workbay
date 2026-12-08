#!/usr/bin/env bash
#
# Check that a commit message follows Conventional Commits
# (https://www.conventionalcommits.org): `type(scope)!: summary`.
#
# Usage:
#   scripts/check-commit-msg.sh <file>          check the message in a file (commit-msg hook)
#   scripts/check-commit-msg.sh --range A..B    check every commit in a range (CI); a merge
#                                               commit fails, since main's history is linear
#
# release-plz reads these types to pick the next version and write the changelog:
# `feat` bumps the minor version, `fix` and the rest bump the patch version, and `!`
# or a `BREAKING CHANGE:` footer marks a breaking change.

set -euo pipefail

TYPES="build|chore|ci|docs|feat|fix|perf|refactor|revert|style|test"
PATTERN="^($TYPES)(\([a-z0-9._/-]+\))?!?: [^ ].{0,99}$"

check_subject() {
  local subject="$1" where="$2"
  # Leave git's own messages alone.
  if [[ "$subject" =~ ^(Merge |Revert \"|fixup! |squash! |amend! ) ]]; then
    return 0
  fi
  if [[ ! "$subject" =~ $PATTERN ]]; then
    echo "error: $where is not a conventional commit:" >&2
    echo "  $subject" >&2
    echo "expected '<type>(<optional scope>): <summary>' with type one of:" >&2
    echo "  ${TYPES//|/, }" >&2
    echo "and a summary under 100 characters, e.g. 'feat(wt): add --pr checkout'" >&2
    return 1
  fi
}

if [[ "${1:-}" == "--range" ]]; then
  range="${2:?usage: $0 --range A..B}"
  status=0
  merges="$(git rev-list --merges "$range")"
  if [[ -n "$merges" ]]; then
    echo "error: these commits are merges; rebase the branch onto main instead:" >&2
    while IFS= read -r sha; do echo "  $sha" >&2; done <<<"$merges"
    status=1
  fi
  while IFS= read -r line; do
    sha="${line%% *}"
    check_subject "${line#* }" "commit $sha" || status=1
  done < <(git log --no-merges --format='%h %s' "$range")
  exit "$status"
fi

file="${1:?usage: $0 <commit-message-file> | --range A..B}"
# The subject is the first line that isn't a comment.
subject="$(grep -v '^#' "$file" | head -n 1)"
check_subject "$subject" "the commit message"
