#!/bin/sh
# Writes backend/apigen/law_table_ext.go and frontend/src/lib/lawTable.js from
# the laws of this data model.
set -e

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
REPO_ROOT=$(dirname "$SCRIPT_DIR")
E2E=${E2E:-$REPO_ROOT/../e2edesign/target/debug/e2e}

"$E2E" check "$SCRIPT_DIR" >/dev/null
go run -C "$REPO_ROOT/backend" ./apigen/lawgen \
  -e2e "$E2E" \
  -model "$SCRIPT_DIR" \
  -out "$REPO_ROOT/backend/apigen/law_table_ext.go" \
  -js "$REPO_ROOT/frontend/src/lib/lawTable.js"
