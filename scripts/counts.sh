#!/usr/bin/env bash
# Prints what cadslate2d.com counted (ADR-0043), per day and event.
#
#   CLOUDFLARE_API_TOKEN=… CLOUDFLARE_ACCOUNT_ID=… scripts/counts.sh [DAYS]
#
# The token needs "Account Analytics: Read". Counts are kept three months.
set -euo pipefail
days=${1:-30}
[[ $days =~ ^[0-9]+$ ]] || { echo "usage: scripts/counts.sh [DAYS]" >&2; exit 2; }
: "${CLOUDFLARE_API_TOKEN:?is not set}" "${CLOUDFLARE_ACCOUNT_ID:?is not set}"
curl --fail-with-body --silent --show-error \
  "https://api.cloudflare.com/client/v4/accounts/$CLOUDFLARE_ACCOUNT_ID/analytics_engine/sql" \
  --header "Authorization: Bearer $CLOUDFLARE_API_TOKEN" \
  --data "SELECT toStartOfInterval(timestamp, INTERVAL '1' DAY) AS day, index1 AS event,
            SUM(_sample_interval) AS count
          FROM cadslate2d_counts
          WHERE timestamp > NOW() - INTERVAL '$days' DAY
          GROUP BY day, event ORDER BY day DESC, event FORMAT TabSeparated"
