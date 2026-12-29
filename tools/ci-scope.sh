#!/usr/bin/env bash
# Says whether the virtual machine jobs (ISO, clean install, upgrades) have to run.
# Usage: ci-scope.sh [BASE_SHA]. Without a base (a push or a manual run) they always do.
set -euo pipefail

base=${1:-}
# Sources that no installation or upgrade test reads. Anything not listed here runs them.
unrelated='^(docs/|tests/|apps/|nxpm/|[^/]+\.md$|\.github/(ISSUE_TEMPLATE/|[^/]+\.md$))'

if [[ -z $base ]]; then
  echo "installer=true"
  exit 0
fi
# Assigned first so that a failed diff stops the job instead of skipping the tests.
files=$(git diff --name-only --no-renames "$base...HEAD")
if [[ -n $files ]] && ! grep -qvE "$unrelated" <<<"$files"; then
  echo "installer=false"
else
  echo "installer=true"
fi
