#!/usr/bin/env bash
set -euo pipefail

orchestrator=olympus-orchestrator
e2e_targets=(agent_slice poc_release_lifecycle)

case "${1:-}" in
  api)
    exec cargo test --locked --package olympus-api
    ;;
  orchestrator)
    excluded=$(jq -cn '$ARGS.positional' --args "${e2e_targets[@]}")
    targets=$(cargo metadata --locked --no-deps --format-version 1 |
      jq -er --arg package "$orchestrator" --argjson excluded "$excluded" '
        .packages[] | select(.name == $package) | .targets[]
        | select(.test and (.kind == ["test"] or .kind == ["example"]))
        | select(.name as $name | $excluded | index($name) | not)
        | [("--" + .kind[0]), .name] | .[]
      ')
    test_args=()
    while IFS= read -r arg; do
      test_args+=("$arg")
    done <<< "$targets"
    cargo test --locked --package "$orchestrator" --lib --bins "${test_args[@]}"
    cargo test --locked --package "$orchestrator" --doc
    # Cargo test normally also checks that non-test examples compile.
    cargo build --locked --package "$orchestrator" --examples
    ;;
  orchestrator-e2e)
    test_args=()
    for target in "${e2e_targets[@]}"; do
      test_args+=(--test "$target")
    done
    exec cargo test --locked --package "$orchestrator" "${test_args[@]}"
    ;;
  workspace)
    exec cargo test --locked --workspace --exclude olympus-api --exclude "$orchestrator"
    ;;
  *)
    echo "Usage: $0 {api|orchestrator|orchestrator-e2e|workspace}" >&2
    exit 2
    ;;
esac
