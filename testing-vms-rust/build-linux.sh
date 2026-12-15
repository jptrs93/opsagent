#!/usr/bin/env bash
# Exercise the deployable bundle layout with the fast test profile.
set -euo pipefail
cd "$(dirname "$0")"
export OPD_STAGE=${OPD_STAGE:-"$PWD/.tmp/stage"}
export OPD_BUILD_PROFILE=${OPD_BUILD_PROFILE:-dev}
../rust/scripts/build-linux.sh
if [[ ${OPD_BUILD_SESSION_CLIENT:-false} == true ]]; then
  ./build-session-client.sh
fi
