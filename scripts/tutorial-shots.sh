#!/usr/bin/env bash
# Takes the tutorial's pictures again (docs/images/tutorial-*.png) by doing
# its steps in the app, from the bundle in web/dist (`make build` or a build
# for the end-to-end tests). Not part of the check: look at each picture
# before committing it.
set -euo pipefail
cd "$(dirname "$0")/../web"
test -f dist/index.html || { echo "web/dist is not built: run \`pnpm --dir web build:e2e\` first." >&2; exit 1; }
pnpm exec playwright test --config playwright.shots.config.ts
