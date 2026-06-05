#!/usr/bin/env python3
"""Publish and bootstrap World Cup group-stage markets with modeled prices."""

from __future__ import annotations

import argparse
import http.client
import json
import math
import os
import shutil
import subprocess
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from decimal import Decimal
from pathlib import Path
from typing import Any


ROOT_DIR = Path(__file__).resolve().parents[1]
DEFAULT_API_BASE = "http://127.0.0.1:8080"
DEFAULT_REQUESTS_FILE = (
    ROOT_DIR / "fixtures" / "fifa-world-cup-2026-group-stage-match-bundle-requests.json"
)
DEFAULT_RANKINGS_FILE = (
    ROOT_DIR / "fixtures" / "fifa-world-cup-2026-team-rankings-2026-05-28.json"
)
DEFAULT_AUTH_USERNAME = "adminseed"
DEFAULT_FAUCET_TARGET_USDC = Decimal("100000000000")
DEFAULT_TIMEOUT_SECONDS = 3600
HOST_TEAMS = {"Mexico", "Canada", "United States"}


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description=(
            "Publish/reconcile FIFA World Cup 2026 group-stage events, mint mock USDC, "
            "and bootstrap each child market with modeled sportsbook-style prices."
        )
    )
    parser.add_argument(
        "--api-base",
        default=os.getenv("API_BASE", DEFAULT_API_BASE),
        help="Backend base URL.",
    )
    parser.add_argument(
        "--requests-file",
        type=Path,
        default=Path(os.getenv("JSON_FILE", DEFAULT_REQUESTS_FILE)),
        help="Group-stage match bundle request file.",
    )
    parser.add_argument(
        "--rankings-file",
        type=Path,
        default=Path(os.getenv("RANKINGS_FILE", DEFAULT_RANKINGS_FILE)),
        help="Team rankings file used by the pricing model.",
    )
    parser.add_argument(
        "--auth-username",
        default=os.getenv("AUTH_USERNAME", DEFAULT_AUTH_USERNAME),
        help="Username attached during admin wallet connect.",
    )
    parser.add_argument(
        "--only-slug",
        help="Process only one event slug.",
    )
    parser.add_argument(
        "--start-slug",
        help="Start processing at this slug, inclusive.",
    )
    parser.add_argument(
        "--limit",
        type=int,
        help="Process only the first N matching fixtures.",
    )
    parser.add_argument(
        "--reverse",
        action="store_true",
        help="Process fixtures in reverse order. Useful because the public board sorts newest-first.",
    )
    parser.add_argument(
        "--inventory-scale",
        type=Decimal,
        default=Decimal("1"),
        help="Multiply all configured inventory amounts by this factor.",
    )
    parser.add_argument(
        "--faucet-target-usdc",
        type=Decimal,
        default=DEFAULT_FAUCET_TARGET_USDC,
        help="Minimum operator balance to enforce before bootstrapping, in whole USDC.",
    )
    parser.add_argument(
        "--skip-faucet",
        action="store_true",
        help="Do not top up the operator wallet with mock USDC.",
    )
    parser.add_argument(
        "--publish-only",
        action="store_true",
        help="Only publish shells and child markets; skip pricing/liquidity.",
    )
    parser.add_argument(
        "--force-bootstrap-all",
        action="store_true",
        help="Bootstrap every market even if it already shows pool liquidity.",
    )
    parser.add_argument(
        "--sleep-seconds",
        type=float,
        default=0.0,
        help="Optional delay between event operations.",
    )
    return parser.parse_args()


def main() -> int:
    args = parse_args()
    ensure_command("cast")
    requests_payload = load_json(args.requests_file)
    requests = requests_payload["requests"]
    rankings_payload = load_json(args.rankings_file)
    rankings = rankings_payload["rankings"]
    env = load_dotenv(ROOT_DIR / ".env")

    admin_private_key = (
        os.getenv("ADMIN_PRIVATE_KEY")
        or env.get("ADMIN_PRIVATE_KEY")
        or os.getenv("XLAYER_OPERATOR_PRIVATE_KEY")
        or env.get("XLAYER_OPERATOR_PRIVATE_KEY")
    )
    if not admin_private_key:
        raise SystemExit("ADMIN_PRIVATE_KEY or XLAYER_OPERATOR_PRIVATE_KEY is required")

    admin_wallet_address = (
        os.getenv("ADMIN_WALLET_ADDRESS")
        or env.get("ADMIN_WALLET_ADDRESS")
        or first_wallet_address(
            os.getenv("ADMIN_WALLET_ADDRESSES") or env.get("ADMIN_WALLET_ADDRESSES")
        )
        or cast_wallet_address(admin_private_key)
    )

    requests = filter_requests(
        requests,
        args.only_slug,
        args.start_slug,
        args.limit,
        args.reverse,
    )
    if not requests:
        raise SystemExit("no matching fixtures selected")

    token = authenticate(args.api_base, admin_wallet_address, admin_private_key, args.auth_username)

    if not args.skip_faucet and not args.publish_only:
        top_up_faucet_balance(
            args.api_base,
            admin_wallet_address,
            args.faucet_target_usdc,
        )

    admin_events = list_admin_events(args.api_base, token)
    events_by_slug = {event["slug"]: event for event in admin_events}

    processed = 0
    for request_body in requests:
        slug = request_body["event"]["slug"]
        title = request_body["event"]["title"]
        event = events_by_slug.get(slug)
        if event is None:
            raise SystemExit(f"event not found for slug {slug}")

        event_id = event["id"]
        print(f"[event] {title}")

        publish_event_shell(args.api_base, token, event_id)
        publish_event_markets(args.api_base, token, event_id)

        if not args.publish_only:
            event_detail = get_admin_event_detail(args.api_base, token, event_id)
            markets_response = get_admin_event_markets(args.api_base, token, event_id)
            bootstrap_items, price_only_items = build_liquidity_plan(
                event_detail["event"],
                markets_response["markets"],
                rankings,
                args.api_base,
                args.inventory_scale,
                args.force_bootstrap_all,
            )

            if bootstrap_items:
                bootstrap_event_liquidity(args.api_base, token, event_id, bootstrap_items)
                print(f"  bootstrap: {len(bootstrap_items)} markets")
            else:
                print("  bootstrap: none")

            for market in price_only_items:
                set_market_prices(
                    args.api_base,
                    token,
                    market["market_id"],
                    market["yes_bps"],
                    market["no_bps"],
                )
                time.sleep(0.5)  # Small delay to avoid nonce conflicts
            if price_only_items:
                print(f"  repriced: {len(price_only_items)} markets")

        processed += 1
        if args.sleep_seconds > 0:
            time.sleep(args.sleep_seconds)

    print()
    print(f"Processed fixtures: {processed}")
    return 0


def ensure_command(name: str) -> None:
    if shutil.which(name) is None:
        raise SystemExit(f"missing required command: {name}")


def load_json(path: Path) -> dict[str, Any]:
    with path.open("r", encoding="utf-8") as handle:
        return json.load(handle)


def load_dotenv(path: Path) -> dict[str, str]:
    if not path.is_file():
        return {}
    env: dict[str, str] = {}
    for line in path.read_text(encoding="utf-8").splitlines():
        stripped = line.strip()
        if not stripped or stripped.startswith("#") or "=" not in stripped:
            continue
        key, value = stripped.split("=", 1)
        env[key.strip()] = value.strip()
    return env


def first_wallet_address(value: str | None) -> str | None:
    if not value:
        return None
    addresses = [part.strip() for part in value.split(",") if part.strip()]
    return addresses[0] if addresses else None


def cast_wallet_address(private_key: str) -> str:
    return run_checked(
        ["cast", "wallet", "address", "--private-key", private_key]
    ).strip()


def cast_wallet_sign(private_key: str, message: str) -> str:
    return run_checked(
        ["cast", "wallet", "sign", "--private-key", private_key, message]
    ).strip()


def run_checked(command: list[str]) -> str:
    completed = subprocess.run(
        command,
        check=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
    return completed.stdout


def authenticate(
    api_base: str,
    wallet_address: str,
    private_key: str,
    username: str,
) -> str:
    challenge = http_json(
        "POST",
        f"{api_base}/admin/auth/wallet/challenge",
        payload={"wallet_address": wallet_address},
    )
    signature = cast_wallet_sign(private_key, challenge["message"])
    connect = http_json(
        "POST",
        f"{api_base}/admin/auth/wallet/connect",
        payload={
            "challenge_id": challenge["challenge_id"],
            "signature": signature,
            "username": username,
        },
    )
    token = connect.get("token")
    if not token:
        raise SystemExit("failed to authenticate admin wallet")
    return token


def http_json(
    method: str,
    url: str,
    *,
    payload: dict[str, Any] | None = None,
    token: str | None = None,
    timeout: int = DEFAULT_TIMEOUT_SECONDS,
) -> dict[str, Any]:
    attempts = 4
    for attempt in range(1, attempts + 1):
        headers = {"content-type": "application/json"}
        if token:
            headers["authorization"] = f"Bearer {token}"
        data = None
        if payload is not None:
            data = json.dumps(payload).encode("utf-8")

        request = urllib.request.Request(url, data=data, headers=headers, method=method)
        try:
            with urllib.request.urlopen(request, timeout=timeout) as response:
                return json.loads(response.read().decode("utf-8"))
        except urllib.error.HTTPError as error:
            body = error.read().decode("utf-8", errors="replace")
            if attempt < attempts and is_retryable_error(error.code, body):
                time.sleep(2.0 * attempt)
                continue
            raise RuntimeError(f"{method} {url} failed: {error.code} {body}") from error
        except urllib.error.URLError as error:
            if attempt < attempts:
                time.sleep(2.0 * attempt)
                continue
            raise
        except http.client.HTTPException:
            if attempt < attempts:
                time.sleep(2.0 * attempt)
                continue
            raise

    raise RuntimeError(f"{method} {url} exhausted retries")


def http_get_public_json(url: str, *, timeout: int = DEFAULT_TIMEOUT_SECONDS) -> dict[str, Any]:
    request = urllib.request.Request(url, method="GET")
    try:
        with urllib.request.urlopen(request, timeout=timeout) as response:
            return json.loads(response.read().decode("utf-8"))
    except urllib.error.HTTPError as error:
        body = error.read().decode("utf-8", errors="replace")
        raise RuntimeError(f"GET {url} failed: {error.code} {body}") from error


def top_up_faucet_balance(api_base: str, wallet_address: str, target_usdc: Decimal) -> None:
    target_raw = decimal_usdc_to_raw(target_usdc)
    query = urllib.parse.urlencode({"address": wallet_address})
    balance_response = http_get_public_json(f"{api_base}/faucet/usdc/balance?{query}")
    current_raw = int(balance_response["balance"])
    if current_raw >= target_raw:
        print(f"[faucet] balance ok: {format_raw_usdc(current_raw)} USDC")
        return

    delta_raw = target_raw - current_raw
    faucet_response = http_json(
        "POST",
        f"{api_base}/faucet/usdc",
        payload={"address": wallet_address, "amount": str(delta_raw)},
    )
    print(
        "[faucet] minted "
        f"{format_raw_usdc(int(faucet_response['amount']))} USDC "
        f"(tx {faucet_response['tx_hash']})"
    )


def decimal_usdc_to_raw(amount: Decimal) -> int:
    raw = (amount * Decimal("1000000")).quantize(Decimal("1"))
    return int(raw)


def format_raw_usdc(amount: int) -> str:
    return f"{Decimal(amount) / Decimal('1000000'):f}"


def filter_requests(
    requests: list[dict[str, Any]],
    only_slug: str | None,
    start_slug: str | None,
    limit: int | None,
    reverse: bool,
) -> list[dict[str, Any]]:
    filtered = list(requests)
    if reverse:
        filtered = list(reversed(filtered))
    if only_slug:
        filtered = [request for request in filtered if request["event"]["slug"] == only_slug]
    elif start_slug:
        start_index = next(
            (
                index
                for index, request in enumerate(filtered)
                if request["event"]["slug"] == start_slug
            ),
            None,
        )
        if start_index is None:
            raise SystemExit(f"start slug not found: {start_slug}")
        filtered = filtered[start_index:]
    if limit is not None:
        filtered = filtered[:limit]
    return filtered


def list_admin_events(api_base: str, token: str) -> list[dict[str, Any]]:
    response = http_json("GET", f"{api_base}/admin/events?limit=500", token=token)
    return response["events"]


def get_admin_event_detail(api_base: str, token: str, event_id: str) -> dict[str, Any]:
    return http_json("GET", f"{api_base}/admin/events/{event_id}", token=token)


def get_admin_event_markets(api_base: str, token: str, event_id: str) -> dict[str, Any]:
    return http_json("GET", f"{api_base}/admin/events/{event_id}/markets?limit=100", token=token)


def publish_event_shell(api_base: str, token: str, event_id: str) -> None:
    try:
        response = http_json("POST", f"{api_base}/admin/events/{event_id}/publish", token=token)
    except RuntimeError as error:
        message = str(error)
        if "409" in message and "event already exists on-chain" in message:
            print("  shell: already on-chain")
            return
        raise
    tx_hash = response["on_chain"].get("tx_hash")
    if tx_hash:
        print(f"  shell: {tx_hash}")


def publish_event_markets(api_base: str, token: str, event_id: str) -> None:
    response = http_json(
        "POST",
        f"{api_base}/admin/events/{event_id}/markets/publish",
        token=token,
    )
    published = sum(1 for market in response["markets"] if market.get("condition_id"))
    print(f"  markets: {published} published")


def set_market_prices(
    api_base: str,
    token: str,
    market_id: str,
    yes_bps: int,
    no_bps: int,
) -> None:
    http_json(
        "POST",
        f"{api_base}/admin/markets/{market_id}/prices",
        token=token,
        payload={"prices": {"yes_bps": yes_bps, "no_bps": no_bps}},
    )


def bootstrap_event_liquidity(
    api_base: str,
    token: str,
    event_id: str,
    items: list[dict[str, Any]],
) -> None:
    http_json(
        "POST",
        f"{api_base}/admin/events/{event_id}/liquidity/bootstrap",
        token=token,
        payload={"liquidity": {"markets": items}},
    )


def build_liquidity_plan(
    event: dict[str, Any],
    markets: list[dict[str, Any]],
    rankings: dict[str, int],
    api_base: str,
    inventory_scale: Decimal,
    force_bootstrap_all: bool,
) -> tuple[list[dict[str, Any]], list[dict[str, Any]]]:
    home_team = event["matchup"]["home"]["name"]
    away_team = event["matchup"]["away"]["name"]
    modeled = model_event_prices(home_team, away_team, rankings)
    bootstrap_items: list[dict[str, Any]] = []
    price_only_items: list[dict[str, Any]] = []

    for market in markets:
        metadata = market.get("market_metadata") or {}
        if not metadata:
            continue
        yes_bps = market_yes_bps(metadata, modeled)
        no_bps = 10_000 - yes_bps
        inventory_usdc = scaled_inventory_usdc(metadata, inventory_scale)
        should_bootstrap = force_bootstrap_all or market_needs_bootstrap(
            api_base,
            market,
            inventory_usdc,
        )
        config = {
            "market_id": market["id"],
            "yes_bps": yes_bps,
            "no_bps": no_bps,
            "inventory_usdc_amount": decimal_string(inventory_usdc),
            "exit_collateral_usdc_amount": "0",
        }
        if should_bootstrap:
            bootstrap_items.append(config)
        else:
            price_only_items.append(config)

    return bootstrap_items, price_only_items


def market_needs_bootstrap(
    api_base: str,
    market: dict[str, Any],
    desired_inventory_usdc: Decimal,
) -> bool:
    condition_id = market.get("condition_id")
    if not condition_id:
        return True

    try:
        response = http_get_public_json(f"{api_base}/markets/{market['id']}/liquidity")
    except Exception:
        return True

    pool = response.get("pool") or {}
    exchange_outcomes = response.get("exchange_outcomes") or []
    amounts = [
        pool.get("idle_yes_total", "0"),
        pool.get("idle_no_total", "0"),
        pool.get("posted_yes_total", "0"),
        pool.get("posted_no_total", "0"),
        pool.get("claimable_collateral_total", "0"),
    ]
    amounts.extend(item.get("available", "0") for item in exchange_outcomes)
    current_max = max((parse_decimal(value) for value in amounts), default=Decimal("0"))
    return current_max < (desired_inventory_usdc * Decimal("0.90"))


def parse_decimal(value: str) -> Decimal:
    return Decimal(str(value))


def scaled_inventory_usdc(metadata: dict[str, Any], inventory_scale: Decimal) -> Decimal:
    market_key = metadata["market_key"]
    selection_key = metadata["selection_key"]
    line = metadata.get("line")

    if market_key == "h2h_3_way":
        base = Decimal("8000000") if selection_key == "draw" else Decimal("10000000")
    elif market_key == "double_chance":
        base = Decimal("12000000")
    elif market_key == "btts":
        base = Decimal("8000000")
    elif market_key == "totals":
        if line == "1.5":
            base = Decimal("10000000")
        elif line == "2.5":
            base = Decimal("9000000")
        else:
            base = Decimal("7000000")
    else:
        base = Decimal("6000000")

    scaled = (base * inventory_scale).quantize(Decimal("0.000001"))
    return scaled


def decimal_string(value: Decimal) -> str:
    normalized = value.normalize()
    if normalized == normalized.to_integral():
        return str(normalized.quantize(Decimal("1")))
    return format(normalized, "f")


def is_retryable_error(status_code: int, body: str) -> bool:
    if status_code in {408, 409, 425, 429, 500, 502, 503, 504}:
        return True
    normalized = body.lower()
    retryable_fragments = (
        "nonce too low",
        "replacement transaction underpriced",
        "already known",
        "temporarily unavailable",
        "timeout",
        "timed out",
        "rate limit",
    )
    return any(fragment in normalized for fragment in retryable_fragments)


def model_event_prices(home_team: str, away_team: str, rankings: dict[str, int]) -> dict[str, float]:
    home_rank = effective_rank(home_team, rankings[home_team])
    away_rank = effective_rank(away_team, rankings[away_team])
    diff = away_rank - home_rank
    abs_diff = abs(diff)

    draw_prob = clamp(0.28 - min(abs_diff, 65) * 0.0016, 0.18, 0.30)
    home_nondraw_share = logistic(diff / 26.0)
    non_draw_prob = 1.0 - draw_prob
    home_win_prob = non_draw_prob * home_nondraw_share
    away_win_prob = non_draw_prob - home_win_prob

    avg_rank = (home_rank + away_rank) / 2.0
    quality_bonus = clamp((42.0 - avg_rank) / 42.0, 0.0, 1.0) * 0.25
    mismatch_bonus = clamp(abs_diff / 65.0, 0.0, 1.0) * 0.60
    low_quality_drag = clamp((avg_rank - 45.0) / 45.0, 0.0, 1.0) * 0.20
    total_goals_lambda = clamp(2.20 + quality_bonus + mismatch_bonus - low_quality_drag, 1.95, 3.35)

    home_strength = max(5.0, 120.0 - home_rank)
    away_strength = max(5.0, 120.0 - away_rank)
    home_share = (home_strength ** 1.30) / ((home_strength ** 1.30) + (away_strength ** 1.30))
    home_share = clamp(home_share, 0.18, 0.82)
    lambda_home = total_goals_lambda * home_share
    lambda_away = total_goals_lambda - lambda_home

    btts = (1.0 - math.exp(-lambda_home)) * (1.0 - math.exp(-lambda_away))
    btts *= 1.0 - min(abs_diff, 70) / 300.0
    btts = clamp(btts, 0.24, 0.74)

    return {
        "home_win": home_win_prob,
        "draw": draw_prob,
        "away_win": away_win_prob,
        "either_team_to_win": non_draw_prob,
        "btts_yes": btts,
        "over_1_5": poisson_tail(total_goals_lambda, 2),
        "over_2_5": poisson_tail(total_goals_lambda, 3),
        "over_3_5": poisson_tail(total_goals_lambda, 4),
    }


def effective_rank(team_name: str, raw_rank: int) -> float:
    return float(raw_rank - 3) if team_name in HOST_TEAMS else float(raw_rank)


def logistic(value: float) -> float:
    return 1.0 / (1.0 + math.exp(-value))


def clamp(value: float, low: float, high: float) -> float:
    return max(low, min(high, value))


def poisson_tail(lam: float, threshold: int) -> float:
    cumulative = 0.0
    for goals in range(threshold):
        cumulative += math.exp(-lam) * (lam ** goals) / math.factorial(goals)
    return clamp(1.0 - cumulative, 0.05, 0.95)


def market_yes_bps(metadata: dict[str, Any], modeled: dict[str, float]) -> int:
    market_key = metadata["market_key"]
    selection_key = metadata["selection_key"]
    line = metadata.get("line")

    if market_key == "h2h_3_way":
        if selection_key == "home":
            probability = modeled["home_win"]
        elif selection_key == "draw":
            probability = modeled["draw"]
        else:
            probability = modeled["away_win"]
    elif market_key == "double_chance":
        probability = modeled["either_team_to_win"]
    elif market_key == "btts":
        probability = modeled["btts_yes"]
    elif market_key == "totals":
        line_key = (line or "").replace(".", "_")
        probability = modeled[f"over_{line_key}"]
    else:
        probability = 0.50

    yes_bps = int(round(probability * 10_000))
    return min(max(yes_bps, 100), 9_900)


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except KeyboardInterrupt:
        raise SystemExit(130)
