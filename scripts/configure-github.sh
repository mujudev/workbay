#!/usr/bin/env bash
#
# Apply the repository settings that keep workbay's CI and releases in maintainers'
# hands. Run it as a repository admin once the repo is public (GitHub's free plan only
# offers rulesets, environments, and the fork approval policy on public repos), and again
# whenever a workflow starts using a new action. Running it twice changes nothing.
#
# Usage: scripts/configure-github.sh [owner/repo]   (default: this checkout's repo)
#
# What it sets:
# - Pull requests from forks wait for a maintainer to approve each workflow run.
# - Workflows get a read-only token by default and can't approve pull requests.
# - Only GitHub's own actions and the ones listed below can run, pinned to a commit.
# - Pull requests merge by rebasing: no merge commits or squash merges, and main's
#   history stays linear.
# - main: no force pushes or deletion; changes go through a pull request with passing CI.
# - A `release` environment that only main can use. Once crates.io trusted publishing is
#   set up (RELEASING.md), crates.io accepts a publish only from a job in it.
# - Only admins can create, move, or delete tags. The release workflow starts on any tag
#   with a version number in it, not just v*, and puts the tag name in shell commands.
# - Dependabot alerts and security updates, secret scanning with push protection, and
#   private vulnerability reporting.
# Admins can bypass the branch and tag rules, so a maintainer can't lock themselves out.

set -euo pipefail

repo="${1:-$(gh repo view --json nameWithOwner --jq .nameWithOwner)}"
failed=0

step() {
  local description="$1"
  shift
  if "$@" >/dev/null; then
    echo "ok    $description"
  else
    echo "FAIL  $description" >&2
    failed=1
  fi
}

# shellcheck disable=SC2329 # called through `step`
api() {
  local method="$1" url="repos/$repo${2:+/$2}" body="${3:-}"
  if [[ -n "$body" ]]; then
    gh api --method "$method" "$url" --input - <<<"$body"
  else
    gh api --method "$method" "$url"
  fi
}

# Creates the ruleset called $1, or replaces it if it exists.
# shellcheck disable=SC2329 # called through `step`
ruleset() {
  local name="$1" body="$2" id
  id="$(gh api "repos/$repo/rulesets" --jq ".[] | select(.name == \"$name\") | .id")"
  if [[ -n "$id" ]]; then
    api PUT "rulesets/$id" "$body"
  else
    api POST rulesets "$body"
  fi
}

# Creates the deployment environment $1, or updates it, so that only main can use it.
# shellcheck disable=SC2329 # called through `step`
environment() {
  local name="$1" branches
  api PUT "environments/$name" \
    '{"deployment_branch_policy": {"protected_branches": false, "custom_branch_policies": true}}' ||
    return
  branches="$(gh api "repos/$repo/environments/$name/deployment-branch-policies" \
    --jq '.branch_policies[].name')" || return
  if ! grep -qx main <<<"$branches"; then
    api POST "environments/$name/deployment-branch-policies" '{"name": "main", "type": "branch"}'
  fi
}

if [[ "$(gh repo view "$repo" --json visibility --jq .visibility)" != "PUBLIC" ]]; then
  echo "note: $repo isn't public, so the steps that need a paid plan will fail" >&2
fi

admin_bypass='[{"actor_id": 5, "actor_type": "RepositoryRole", "bypass_mode": "always"}]'

# The "CI passed" job in .github/workflows/ci.yml, which passes only when every other job
# does. 15368 is the GitHub Actions app, so other apps can't satisfy the check by posting
# a status with the same name.
checks='{"context": "CI passed", "integration_id": 15368}'

step "rebase merges only; delete branches after merge; no wiki" \
  api PATCH "" '{
    "allow_rebase_merge": true,
    "allow_merge_commit": false,
    "allow_squash_merge": false,
    "delete_branch_on_merge": true,
    "has_wiki": false
  }'

step "fork pull requests need a maintainer's approval to run workflows" \
  api PUT actions/permissions/fork-pr-contributor-approval \
  '{"approval_policy": "all_external_contributors"}'

step "workflow tokens are read-only and can't approve pull requests" \
  api PUT actions/permissions/workflow \
  '{"default_workflow_permissions": "read", "can_approve_pull_request_reviews": false}'

step "only selected actions, pinned to a commit" \
  api PUT actions/permissions \
  '{"enabled": true, "allowed_actions": "selected", "sha_pinning_required": true}'

# The list also needs the actions a composite action calls: release-plz/action runs
# taiki-e/install-action, cargo-bins/cargo-binstall, and release-plz/git-config. It pins
# them to commits, so pinning release-plz/action pins them too.
step "allowed actions: GitHub's own and the ones the workflows use" \
  api PUT actions/permissions/selected-actions '{
    "github_owned_allowed": true,
    "verified_allowed": false,
    "patterns_allowed": [
      "Swatinem/rust-cache@*",
      "EmbarkStudios/cargo-deny-action@*",
      "crate-ci/typos@*",
      "zizmorcore/zizmor-action@*",
      "release-plz/action@*",
      "release-plz/git-config@*",
      "taiki-e/install-action@*",
      "cargo-bins/cargo-binstall@*"
    ]
  }'

step "ruleset: main needs a pull request with passing CI and linear history" \
  ruleset main "{
    \"name\": \"main\",
    \"target\": \"branch\",
    \"enforcement\": \"active\",
    \"conditions\": {\"ref_name\": {\"include\": [\"~DEFAULT_BRANCH\"], \"exclude\": []}},
    \"bypass_actors\": $admin_bypass,
    \"rules\": [
      {\"type\": \"deletion\"},
      {\"type\": \"non_fast_forward\"},
      {\"type\": \"required_linear_history\"},
      {\"type\": \"pull_request\", \"parameters\": {
        \"required_approving_review_count\": 0,
        \"dismiss_stale_reviews_on_push\": true,
        \"require_code_owner_review\": false,
        \"require_last_push_approval\": false,
        \"required_review_thread_resolution\": false,
        \"allowed_merge_methods\": [\"rebase\"]
      }},
      {\"type\": \"required_status_checks\", \"parameters\": {
        \"strict_required_status_checks_policy\": false,
        \"required_status_checks\": [$checks]
      }}
    ]
  }"

step "ruleset: only admins create, move, or delete tags" \
  ruleset tags "{
    \"name\": \"tags\",
    \"target\": \"tag\",
    \"enforcement\": \"active\",
    \"conditions\": {\"ref_name\": {\"include\": [\"~ALL\"], \"exclude\": []}},
    \"bypass_actors\": $admin_bypass,
    \"rules\": [{\"type\": \"creation\"}, {\"type\": \"update\"}, {\"type\": \"deletion\"}]
  }"

step "environment: release, usable only from main" environment release

step "Dependabot alerts" api PUT vulnerability-alerts
step "Dependabot security updates" api PUT automated-security-fixes
step "private vulnerability reporting" api PUT private-vulnerability-reporting
step "secret scanning with push protection" \
  api PATCH "" '{"security_and_analysis": {
    "secret_scanning": {"status": "enabled"},
    "secret_scanning_push_protection": {"status": "enabled"}
  }}'

exit "$failed"
