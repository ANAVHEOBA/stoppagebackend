#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
API_BASE="${API_BASE:-http://127.0.0.1:8080}"
WALLET_COUNT="${WALLET_COUNT:-15}"
# Raw USDC units, not human-readable dollars. Default is 1,000,000 USDC per wallet.
FAUCET_AMOUNT_USDC="${FAUCET_AMOUNT_USDC:-1000000000000}"
GAS_TOPUP_OKB="${GAS_TOPUP_OKB:-0.01}"
OUTPUT_FILE="${OUTPUT_FILE:-$ROOT_DIR/tmp/faucet-wallets-$(date -u +%Y%m%dT%H%M%SZ).json}"

if [[ -f "$ROOT_DIR/.env" ]]; then
  set -a
  # shellcheck disable=SC1091
  source "$ROOT_DIR/.env"
  set +a
fi

ADMIN_WALLET_ADDRESSES_VALUE="${ADMIN_WALLET_ADDRESSES:-}"
PRIMARY_ADDRESS="${PRIMARY_ADDRESS:-${ADMIN_WALLET_ADDRESS:-${ADMIN_WALLET_ADDRESSES_VALUE%%,*}}}"
OPERATOR_PRIVATE_KEY="${OPERATOR_PRIVATE_KEY:-${XLAYER_OPERATOR_PRIVATE_KEY:-}}"
USDC_ADDRESS="${USDC_ADDRESS:-${XLAYER_USDC_ADDRESS:-}}"
RPC_URL="${RPC_URL:-${XLAYER_RPC_URL:-}}"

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

if [[ -z "${PRIMARY_ADDRESS:-}" ]]; then
  echo "PRIMARY_ADDRESS or ADMIN_WALLET_ADDRESS is required" >&2
  exit 1
fi

if [[ -z "${OPERATOR_PRIVATE_KEY:-}" ]]; then
  echo "OPERATOR_PRIVATE_KEY or XLAYER_OPERATOR_PRIVATE_KEY is required" >&2
  exit 1
fi

if [[ -z "${USDC_ADDRESS:-}" ]]; then
  echo "USDC_ADDRESS or XLAYER_USDC_ADDRESS is required" >&2
  exit 1
fi

if [[ -z "${RPC_URL:-}" ]]; then
  echo "RPC_URL or XLAYER_RPC_URL is required" >&2
  exit 1
fi

mkdir -p "$(dirname "$OUTPUT_FILE")"

GENERATED_WALLETS_JSON="$(cast wallet new -n "$WALLET_COUNT" --json)"
SUMMARY_JSON="$(
  jq -n \
    --arg generated_at "$(date -u +%Y-%m-%dT%H:%M:%SZ)" \
    --arg api_base "$API_BASE" \
    --arg primary_address "$PRIMARY_ADDRESS" \
    --arg faucet_amount_usdc "$FAUCET_AMOUNT_USDC" \
    --arg gas_topup_okb "$GAS_TOPUP_OKB" \
    --argjson wallets "$GENERATED_WALLETS_JSON" \
    '{
      generated_at: $generated_at,
      api_base: $api_base,
      primary_address: $primary_address,
      faucet_amount_usdc: $faucet_amount_usdc,
      gas_topup_okb: $gas_topup_okb,
      wallets: $wallets
    }'
)"

printf '%s\n' "$SUMMARY_JSON" > "$OUTPUT_FILE"

operator_address="$(cast wallet address --private-key "$OPERATOR_PRIVATE_KEY")"
echo "wallets written to $OUTPUT_FILE"
echo "primary address: $PRIMARY_ADDRESS"
echo "operator address: $operator_address"
echo

for index in $(seq 0 $((WALLET_COUNT - 1))); do
  wallet_address="$(jq -r ".[$index].address" <<<"$GENERATED_WALLETS_JSON")"
  wallet_private_key="$(jq -r ".[$index].private_key" <<<"$GENERATED_WALLETS_JSON")"
  human_index="$((index + 1))"

  echo "[$human_index/$WALLET_COUNT] generating faucet balance for $wallet_address"
  faucet_response="$(
    curl -fsS "$API_BASE/faucet/usdc" \
      -H 'content-type: application/json' \
      --data "{\"address\":\"$wallet_address\",\"amount\":\"$FAUCET_AMOUNT_USDC\"}"
  )"
  echo "  faucet tx: $(jq -r '.tx_hash' <<<"$faucet_response")"

  echo "  topping up gas: ${GAS_TOPUP_OKB} OKB"
  cast send \
    --private-key "$OPERATOR_PRIVATE_KEY" \
    --rpc-url "$RPC_URL" \
    --value "${GAS_TOPUP_OKB}ether" \
    "$wallet_address" >/dev/null

  echo "  sweeping USDC to primary"
  cast send \
    --private-key "$wallet_private_key" \
    --rpc-url "$RPC_URL" \
    "$USDC_ADDRESS" \
    "transfer(address,uint256)" \
    "$PRIMARY_ADDRESS" \
    "$FAUCET_AMOUNT_USDC" >/dev/null

  echo "  done"
done

echo
echo "sweep complete"
