#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
API_BASE="${API_BASE:-http://127.0.0.1:8080}"
JSON_FILE="${JSON_FILE:-$ROOT_DIR/fixtures/fifa-world-cup-2026-group-stage-match-bundle-requests.json}"
AUTH_USERNAME="${AUTH_USERNAME:-adminseed}"

if [[ -f "$ROOT_DIR/.env" ]]; then
  set -a
  # shellcheck disable=SC1091
  source "$ROOT_DIR/.env"
  set +a
fi

ADMIN_WALLET_ADDRESS="${ADMIN_WALLET_ADDRESS:-${ADMIN_WALLET_ADDRESSES%%,*}}"
ADMIN_PRIVATE_KEY="${ADMIN_PRIVATE_KEY:-${XLAYER_OPERATOR_PRIVATE_KEY:-}}"

require_command() {
  local command_name="$1"
  if ! command -v "$command_name" >/dev/null 2>&1; then
    echo "missing required command: $command_name" >&2
    exit 1
  fi
}

require_command curl
require_command jq
require_command cast

if [[ -z "${ADMIN_WALLET_ADDRESS:-}" ]]; then
  echo "ADMIN_WALLET_ADDRESS is required" >&2
  exit 1
fi

if [[ -z "${ADMIN_PRIVATE_KEY:-}" ]]; then
  echo "ADMIN_PRIVATE_KEY or XLAYER_OPERATOR_PRIVATE_KEY is required" >&2
  exit 1
fi

TOKEN=""
EVENTS_JSON=""

authenticate() {
  local challenge_response challenge_id challenge_message signature connect_payload connect_response

  challenge_response="$(
    curl -fsS "$API_BASE/admin/auth/wallet/challenge" \
      -H 'content-type: application/json' \
      --data "{\"wallet_address\":\"$ADMIN_WALLET_ADDRESS\"}"
  )"
  challenge_id="$(jq -r '.challenge_id' <<<"$challenge_response")"
  challenge_message="$(jq -r '.message' <<<"$challenge_response")"
  signature="$(cast wallet sign --private-key "$ADMIN_PRIVATE_KEY" "$challenge_message")"
  connect_payload="$(
    jq -n \
      --arg challenge_id "$challenge_id" \
      --arg signature "$signature" \
      --arg username "$AUTH_USERNAME" \
      '{challenge_id: $challenge_id, signature: $signature, username: $username}'
  )"
  connect_response="$(
    curl -fsS "$API_BASE/admin/auth/wallet/connect" \
      -H 'content-type: application/json' \
      --data "$connect_payload"
  )"
  TOKEN="$(jq -r '.token' <<<"$connect_response")"

  if [[ -z "$TOKEN" || "$TOKEN" == "null" ]]; then
    echo "failed to authenticate admin wallet" >&2
    echo "$connect_response" >&2
    exit 1
  fi
}

api_get() {
  local path="$1"
  curl -fsS "$API_BASE$path" -H "authorization: Bearer $TOKEN"
}

api_post() {
  local path="$1"
  curl -fsS "$API_BASE$path" -X POST -H "authorization: Bearer $TOKEN"
}

refresh_events() {
  EVENTS_JSON="$(api_get '/admin/events?limit=500')"
}

event_status_by_slug() {
  local slug="$1"
  jq -r --arg slug "$slug" '.events[] | select(.slug == $slug) | .publication_status' <<<"$EVENTS_JSON" | head -n 1
}

event_id_by_slug() {
  local slug="$1"
  jq -r --arg slug "$slug" '.events[] | select(.slug == $slug) | .id' <<<"$EVENTS_JSON" | head -n 1
}

main() {
  local published_now=0
  local already_published=0

  authenticate
  refresh_events

  while IFS= read -r request; do
    local slug title event_id status

    slug="$(jq -r '.event.slug' <<<"$request")"
    title="$(jq -r '.event.title' <<<"$request")"
    event_id="$(event_id_by_slug "$slug")"
    status="$(event_status_by_slug "$slug")"

    if [[ -z "$event_id" || "$event_id" == "null" ]]; then
      echo "missing event for slug: $slug" >&2
      exit 1
    fi

    if [[ "$status" == "published" ]]; then
      already_published=$((already_published + 1))
      echo "published: $title"
      continue
    fi

    api_post "/admin/events/$event_id/publish" >/dev/null
    api_post "/admin/events/$event_id/markets/publish" >/dev/null

    published_now=$((published_now + 1))
    echo "published-now: $title"
  done < <(jq -c '.requests[]' "$JSON_FILE")

  echo
  echo "Publish complete."
  echo "Published this run: $published_now"
  echo "Already published: $already_published"
}

main "$@"
