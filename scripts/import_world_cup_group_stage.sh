#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
API_BASE="${API_BASE:-http://127.0.0.1:8080}"
JSON_FILE="${JSON_FILE:-$ROOT_DIR/fixtures/fifa-world-cup-2026-group-stage-match-bundle-requests.json}"
IMAGE_DIR="${IMAGE_DIR:-$ROOT_DIR/stopggaeimage}"
PUBLISH_MODE="${PUBLISH_MODE:-draft}"
AUTH_USERNAME="${AUTH_USERNAME:-adminseed}"
FORCE_IMAGE_UPLOAD="${FORCE_IMAGE_UPLOAD:-0}"
IMAGE_SCOPE="${IMAGE_SCOPE:-world-cup-2026-flags}"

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

if [[ ! -f "$JSON_FILE" ]]; then
  echo "missing JSON file: $JSON_FILE" >&2
  exit 1
fi

if [[ ! -d "$IMAGE_DIR" ]]; then
  echo "missing image directory: $IMAGE_DIR" >&2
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

  if [[ -z "$challenge_id" || "$challenge_id" == "null" ]]; then
    echo "failed to obtain challenge id" >&2
    echo "$challenge_response" >&2
    exit 1
  fi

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

api_post_json() {
  local path="$1"
  local body="$2"
  curl -fsS "$API_BASE$path" \
    -H "authorization: Bearer $TOKEN" \
    -H 'content-type: application/json' \
    --data "$body"
}

refresh_events() {
  EVENTS_JSON="$(api_get '/admin/events?limit=500')"
}

event_record_by_slug() {
  local slug="$1"
  jq -c --arg slug "$slug" '.events[] | select(.slug == $slug)' <<<"$EVENTS_JSON" | head -n 1
}

event_id_by_slug() {
  local slug="$1"
  jq -r --arg slug "$slug" '.events[] | select(.slug == $slug) | .id' <<<"$EVENTS_JSON" | head -n 1
}

event_has_team_images() {
  local slug="$1"
  jq -e --arg slug "$slug" '
    .events[]
    | select(.slug == $slug)
    | .matchup.home.image_url != null and .matchup.away.image_url != null
  ' <<<"$EVENTS_JSON" >/dev/null
}

resolve_team_image_path() {
  local team_name="$1"
  local file_name

  case "$team_name" in
    "Brazil") file_name="Brazil.jpeg" ;;
    "Canada") file_name="canada.png" ;;
    "Curaçao") file_name="Curaçao.png" ;;
    "Czechia") file_name="czec flag.png" ;;
    "Mexico") file_name="Flag_of_Mexico.svg.png" ;;
    "South Africa") file_name="Flag_of_South_Africa.svg.png" ;;
    "South Korea") file_name="southkorea.png" ;;
    "Switzerland") file_name="Switzerland.jpeg" ;;
    "Türkiye") file_name="Türkiye.png" ;;
    *) file_name="$team_name.png" ;;
  esac

  printf '%s/%s\n' "$IMAGE_DIR" "$file_name"
}

patch_match_images() {
  local event_id="$1"
  local home_team="$2"
  local away_team="$3"
  local home_path away_path
  local -a curl_args

  home_path="$(resolve_team_image_path "$home_team")"
  away_path="$(resolve_team_image_path "$away_team")"

  curl_args=(
    curl -fsS "$API_BASE/admin/events/$event_id/matchup/images"
    -X PATCH
    -H "authorization: Bearer $TOKEN"
    -F "scope=$IMAGE_SCOPE"
  )

  if [[ -f "$home_path" ]]; then
    curl_args+=(-F "home_file=@$home_path")
  else
    echo "warning: missing home image for $home_team at $home_path" >&2
  fi

  if [[ -f "$away_path" ]]; then
    curl_args+=(-F "away_file=@$away_path")
  else
    echo "warning: missing away image for $away_team at $away_path" >&2
  fi

  if [[ ! -f "$home_path" && ! -f "$away_path" ]]; then
    return 1
  fi

  "${curl_args[@]}" >/dev/null
}

main() {
  local created_count=0
  local existing_count=0
  local image_patched_count=0
  local image_skipped_count=0
  local image_missing_count=0

  authenticate
  refresh_events

  while IFS= read -r request; do
    local slug title home_team away_team event_id request_body

    slug="$(jq -r '.event.slug' <<<"$request")"
    title="$(jq -r '.event.title' <<<"$request")"
    home_team="$(jq -r '.event.matchup.home.name' <<<"$request")"
    away_team="$(jq -r '.event.matchup.away.name' <<<"$request")"
    event_id="$(event_id_by_slug "$slug")"

    if [[ -n "$event_id" && "$event_id" != "null" ]]; then
      existing_count=$((existing_count + 1))
      echo "exists: $title"
    else
      request_body="$(
        jq -c --arg publish_mode "$PUBLISH_MODE" '
          .publish.mode = $publish_mode
          | .event.tag_slugs |= unique
        ' <<<"$request"
      )"
      api_post_json '/admin/events/matches' "$request_body" >/dev/null
      refresh_events
      event_id="$(event_id_by_slug "$slug")"

      if [[ -z "$event_id" || "$event_id" == "null" ]]; then
        echo "failed to look up created event id for $slug" >&2
        exit 1
      fi

      created_count=$((created_count + 1))
      echo "created: $title"
    fi

    if [[ "$FORCE_IMAGE_UPLOAD" != "1" ]] && event_has_team_images "$slug"; then
      image_skipped_count=$((image_skipped_count + 1))
      continue
    fi

    if patch_match_images "$event_id" "$home_team" "$away_team"; then
      image_patched_count=$((image_patched_count + 1))
      echo "images: $title"
    else
      image_missing_count=$((image_missing_count + 1))
      echo "images-missing: $title" >&2
    fi
  done < <(jq -c '.requests[]' "$JSON_FILE")

  echo
  echo "Import complete."
  echo "Created: $created_count"
  echo "Existing: $existing_count"
  echo "Images patched: $image_patched_count"
  echo "Images skipped: $image_skipped_count"
  echo "Images missing: $image_missing_count"
}

main "$@"
