#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

if [[ -f "$ROOT_DIR/.env" ]]; then
  set -a
  # shellcheck disable=SC1091
  source "$ROOT_DIR/.env"
  set +a
fi

WALLET_FILE="${WALLET_FILE:-$ROOT_DIR/tmp/faucet-wallets-20260528T151352Z.json}"
PRIMARY_ADDRESS="${PRIMARY_ADDRESS:-${ADMIN_WALLET_ADDRESS:-${ADMIN_WALLET_ADDRESSES%%,*}}}"
RPC_URL="${RPC_URL:-${XLAYER_RPC_URL:-}}"
RESERVE_WEI="${RESERVE_WEI:-2000000000000000}"

require_command() {
  local command_name="$1"
  if ! command -v "$command_name" >/dev/null 2>&1; then
    echo "missing required command: $command_name" >&2
    exit 1
  fi
}

require_command jq
require_command cast

if [[ -z "${PRIMARY_ADDRESS:-}" ]]; then
  echo "PRIMARY_ADDRESS or ADMIN_WALLET_ADDRESS is required" >&2
  exit 1
fi

if [[ -z "${RPC_URL:-}" ]]; then
  echo "RPC_URL or XLAYER_RPC_URL is required" >&2
  exit 1
fi

if [[ ! -f "$WALLET_FILE" ]]; then
  echo "wallet file not found: $WALLET_FILE" >&2
  exit 1
fi

wallets_json="$(
  jq -c '
    if type == "array" then .
    elif has("wallets") then .wallets
    else error("unsupported wallet file format")
    end
  ' "$WALLET_FILE"
)"

wallet_count="$(jq 'length' <<<"$wallets_json")"
total_sent_wei=0

echo "primary address: $PRIMARY_ADDRESS"
echo "rpc url: $RPC_URL"
echo "wallet file: $WALLET_FILE"
echo "reserve per wallet: $RESERVE_WEI wei"
echo "wallet count: $wallet_count"
echo

for index in $(seq 0 $((wallet_count - 1))); do
  wallet_address="$(jq -r ".[$index].address" <<<"$wallets_json")"
  wallet_private_key="$(jq -r ".[$index].private_key" <<<"$wallets_json")"
  balance_wei="$(cast balance "$wallet_address" --rpc-url "$RPC_URL")"

  if [[ "$balance_wei" =~ ^[0-9]+$ ]] && (( balance_wei > RESERVE_WEI )); then
    send_wei=$((balance_wei - RESERVE_WEI))
    echo "[$((index + 1))/$wallet_count] sweeping $send_wei wei from $wallet_address"
    cast send \
      --private-key "$wallet_private_key" \
      --rpc-url "$RPC_URL" \
      --value "$send_wei" \
      "$PRIMARY_ADDRESS" \
      >/dev/null
    total_sent_wei=$((total_sent_wei + send_wei))
    echo "  balance before: $balance_wei"
    echo "  sent: $send_wei"
  else
    echo "[$((index + 1))/$wallet_count] skipping $wallet_address balance=$balance_wei"
  fi
done

primary_balance_wei="$(cast balance "$PRIMARY_ADDRESS" --rpc-url "$RPC_URL")"
echo
echo "total swept wei: $total_sent_wei"
echo "primary balance wei: $primary_balance_wei"
