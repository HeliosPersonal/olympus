#!/usr/bin/env bash
# One CI shard of the Rust tests. A shard either names its test targets or takes what no other
# shard named, so a new test target or crate is never left out.
set -euo pipefail

api=olympus-api
orchestrator=olympus-orchestrator

# Targets of olympus-api that have their own shard.
api_rework=(delivery_rework)
api_delivery=(delivery_runtime candidate_merge)
api_backup=(backup_restore identity_boundary paired_verification scoped_tools)
# Targets of olympus-orchestrator that have their own shard.
orchestrator_runtime=(delivery_runtime)
e2e_agent=(agent_slice)
e2e_release=(poc_release_lifecycle)
# The longest test of delivery_runtime, which mostly waits for minute-long intervals. A renamed
# test runs in orchestrator-runtime.
approval_test=fixture_process_reaches_approval
# One test that builds an agent image. It is the only test of its name in the workspace.
image_test=dotnet_image_builds_and_tests_a_fixture

# Every package that has no shard of its own.
rest=(--locked --workspace --exclude "$api" --exclude "$orchestrator")

# Runs the named test targets of a package. Arguments after `--` go to the test binaries.
run_targets() {
  local package=$1
  shift
  local args=()
  while [[ $# -gt 0 && $1 != -- ]]; do
    args+=(--test "$1")
    shift
  done
  cargo test --locked --package "$package" "${args[@]}" "$@"
}

# Runs the unit, binary, example and documentation tests of a package and every integration test
# target that is not named after the package.
run_remaining() {
  local package=$1 targets arg
  shift
  local excluded
  excluded=$(jq -cn '$ARGS.positional' --args "$@")
  targets=$(cargo metadata --locked --no-deps --format-version 1 |
    jq -er --arg package "$package" --argjson excluded "$excluded" '
      .packages[] | select(.name == $package) | .targets[]
      | select(.test and (.kind == ["test"] or .kind == ["example"]))
      | select(.name as $name | $excluded | index($name) | not)
      | [("--" + .kind[0]), .name] | .[]
    ')
  local args=()
  while IFS= read -r arg; do
    args+=("$arg")
  done <<< "$targets"
  cargo test --locked --package "$package" --lib --bins "${args[@]}"
  cargo test --locked --package "$package" --doc
  # Cargo test normally also checks that non-test examples compile.
  cargo build --locked --package "$package" --examples
}

case "${1:-}" in
  api)
    run_remaining "$api" "${api_rework[@]}" "${api_delivery[@]}" "${api_backup[@]}"
    ;;
  api-rework)
    run_targets "$api" "${api_rework[@]}"
    ;;
  api-delivery)
    run_targets "$api" "${api_delivery[@]}"
    ;;
  api-backup)
    run_targets "$api" "${api_backup[@]}"
    ;;
  orchestrator)
    run_remaining "$orchestrator" "${orchestrator_runtime[@]}" "${e2e_agent[@]}" "${e2e_release[@]}"
    ;;
  orchestrator-runtime)
    run_targets "$orchestrator" "${orchestrator_runtime[@]}" -- --skip "$approval_test"
    ;;
  orchestrator-approval)
    run_targets "$orchestrator" "${orchestrator_runtime[@]}" -- --exact "$approval_test"
    ;;
  e2e-agent)
    run_targets "$orchestrator" "${e2e_agent[@]}"
    ;;
  e2e-release)
    run_targets "$orchestrator" "${e2e_release[@]}"
    ;;
  workspace)
    exec cargo test "${rest[@]}" -- --skip "$image_test"
    ;;
  toolchain-image)
    # The same packages as the workspace shard, so the features and the build cache match.
    exec cargo test "${rest[@]}" --test toolchain_image
    ;;
  *)
    echo "Usage: $0 {api|api-rework|api-delivery|api-backup|orchestrator|orchestrator-runtime|orchestrator-approval|e2e-agent|e2e-release|workspace|toolchain-image}" >&2
    exit 2
    ;;
esac
