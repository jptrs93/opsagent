#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$PATH"
export OPD_BIN_DIR="${OPD_BIN_DIR:-$(cd ../rust && pwd)/target/debug}"
case "${1:-local}" in
  all)
    ./run.sh local
    OPD_BROWSER_CHECK=true OPD_BUILD_WEB=false ./systemd.sh
    OPD_PREBUILT=true ./remote.sh
    ;;
  local|native|browser|custody)
    mode=${1:-local}
    if [[ ${OPD_PREBUILT:-false} != true ]]; then
      (cd ../rust && cargo build --locked -p node)
    fi
    if [[ $mode != browser ]]; then
      toolchain=$(cd ../rust && rustup show active-toolchain | cut -d ' ' -f 1)
      CARGO_TARGET_DIR=../rust/target cargo "+$toolchain" test --locked -- --nocapture
    fi
    if [[ $mode != native ]]; then
      if [[ ${OPD_PREBUILT:-false} != true ]]; then
        (cd ../frontend-rust && pnpm install --frozen-lockfile && pnpm run build)
      fi
      (cd e2e && npm ci --prefer-offline --no-audit --no-fund)
      if [[ $mode == custody ]]; then
        for suite in standard tdh2a; do
          echo "Checking browser custody with $suite"
          OPD_TEST_CUSTODY=$suite node browser.mjs
        done
      else
        node browser.mjs
      fi
    fi
    ;;
  systemd) exec ./systemd.sh ;;
  remote) exec ./remote.sh ;;
  vm)
    shift
    go run ./test-orchestrator run "$@"
    ;;
  *)
    echo "usage: $0 [all | local | native | browser | custody | systemd | remote | vm]" >&2
    exit 2
    ;;
esac
