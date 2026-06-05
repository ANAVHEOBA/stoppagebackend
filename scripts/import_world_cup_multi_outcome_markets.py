#!/usr/bin/env python3
"""Create World Cup standalone multi-outcome futures and knockout-slot markets."""

from __future__ import annotations

import argparse
import json
import os
import shutil
import subprocess
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path
from typing import Any


ROOT_DIR = Path(__file__).resolve().parents[1]
DEFAULT_API_BASE = "http://127.0.0.1:8080"
DEFAULT_MARKETS_FILE = ROOT_DIR / "fixtures" / "fifa-world-cup-2026-multi-outcome-markets.json"
DEFAULT_SCHEDULE_FILE = ROOT_DIR / "fixtures" / "fifa-world-cup-2026-match-bundle-requests.json"
DEFAULT_AUTH_USERNAME = "adminseed"
DEFAULT_RESOLUTION_TIMEZONE = "UTC"


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description=(
            "Create standalone World Cup multi-outcome markets for the outright winner "
            "and each knockout match winner slot."
        )
    )
    parser.add_argument(
        "--api-base",
        default=os.getenv("API_BASE", DEFAULT_API_BASE),
        help="Backend base URL.",
    )
    parser.add_argument(
        "--markets-file",
        type=Path,
        default=Path(os.getenv("JSON_FILE", DEFAULT_MARKETS_FILE)),
        help="Fixture file with contender probabilities and generation config.",
    )
    parser.add_argument(
        "--schedule-file",
        type=Path,
        default=Path(os.getenv("SCHEDULE_FILE", DEFAULT_SCHEDULE_FILE)),
        help="Full World Cup schedule bundle file used for knockout match timing.",
    )
    parser.add_argument(
        "--image-file",
        type=Path,
        help="Optional override for the shared futures image file.",
    )
    parser.add_argument(
        "--auth-username",
        default=os.getenv("AUTH_USERNAME", DEFAULT_AUTH_USERNAME),
        help="Username attached during admin wallet connect.",
    )
    parser.add_argument(
        "--publish-mode",
        choices=["draft", "publish"],
        default=os.getenv("PUBLISH_MODE", "publish"),
        help="Whether to create these markets as drafts or publish them immediately.",
    )
    parser.add_argument(
        "--skip-image-upload",
        action="store_true",
        help="Do not upload the shared image asset before creation.",
    )
    parser.add_argument(
        "--only-match-number",
        type=int,
        action="append",
        help="Create only the requested knockout match number. May be passed multiple times.",
    )
    parser.add_argument(
        "--skip-outright",
        action="store_true",
        help="Do not create the outright winner market.",
    )
    parser.add_argument(
        "--dry-run",
        action="store_true",
        help="Print the generated slugs/titles without creating anything.",
    )
    return parser.parse_args()


def main() -> int:
    args = parse_args()
    ensure_command("cast")
    ensure_command("curl")

    fixture = load_json(args.markets_file)
    schedule = load_json(args.schedule_file)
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
        or first_wallet_address(os.getenv("ADMIN_WALLET_ADDRESSES") or env.get("ADMIN_WALLET_ADDRESSES"))
        or cast_wallet_address(admin_private_key)
    )
    oracle_address = (
        os.getenv("ORACLE_ADDRESS")
        or env.get("ORACLE_ADDRESS")
        or admin_wallet_address
    )

    image_url: str | None = None
    image_path = args.image_file or (ROOT_DIR / fixture["shared_asset"]["relative_path"])

    if not args.dry_run:
        token = authenticate(
            args.api_base,
            admin_wallet_address,
            admin_private_key,
            args.auth_username,
        )

        if not args.skip_image_upload:
            if image_path.is_file():
                image_url = upload_shared_image(
                    args.api_base,
                    token,
                    image_path,
                    fixture["shared_asset"]["scope"],
                )
            else:
                print(f"warning: shared image not found at {image_path}", file=sys.stderr)

        existing_events = list_admin_events(args.api_base, token)
        existing_slugs = {event["slug"]: event for event in existing_events}
    else:
        token = ""
        existing_slugs = {}

    markets = build_market_requests(
        fixture=fixture,
        schedule=schedule,
        oracle_address=oracle_address,
        image_url=image_url,
        publish_mode=args.publish_mode,
        only_match_numbers=set(args.only_match_number or []),
        include_outright=not args.skip_outright,
    )

    created = 0
    skipped = 0
    for payload in markets:
        slug = payload["market"]["slug"]
        title = payload["market"]["title"]

        if args.dry_run:
            print(f"{slug}: {title}")
            continue

        if slug in existing_slugs:
            skipped += 1
            status = existing_slugs[slug].get("publication_status", "unknown")
            print(f"exists ({status}): {title}")
            continue

        http_json(
            "POST",
            f"{args.api_base}/admin/markets",
            payload=payload,
            token=token,
        )
        created += 1
        print(f"created: {title}")
        time.sleep(0.35)

    if args.dry_run:
        print()
        print(f"Generated markets: {len(markets)}")
    else:
        print()
        print("Import complete.")
        print(f"Created: {created}")
        print(f"Skipped existing: {skipped}")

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
    return run_checked(["cast", "wallet", "address", "--private-key", private_key]).strip()


def cast_wallet_sign(private_key: str, message: str) -> str:
    return run_checked(["cast", "wallet", "sign", "--private-key", private_key, message]).strip()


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
    timeout: int = 120,
) -> dict[str, Any]:
    headers = {"content-type": "application/json"}
    if token:
        headers["authorization"] = f"Bearer {token}"
    data = None
    if payload is not None:
        data = json.dumps(payload).encode("utf-8")

    request = urllib.request.Request(url, data=data, headers=headers, method=method)
    try:
        with urllib.request.urlopen(request, timeout=timeout) as response:
            body = response.read().decode("utf-8")
            return json.loads(body) if body else {}
    except urllib.error.HTTPError as error:
        body = error.read().decode("utf-8", errors="replace")
        raise SystemExit(f"{method} {url} failed with {error.code}: {body}") from error


def upload_shared_image(api_base: str, token: str, image_path: Path, scope: str) -> str:
    response = run_checked(
        [
            "curl",
            "-fsS",
            f"{api_base}/admin/uploads/images",
            "-H",
            f"authorization: Bearer {token}",
            "-F",
            f"scope={scope}",
            "-F",
            f"file=@{image_path}",
        ]
    )
    payload = json.loads(response)
    return payload["asset"]["gateway_url"]


def list_admin_events(api_base: str, token: str) -> list[dict[str, Any]]:
    response = http_json("GET", f"{api_base}/admin/events?limit=1000", token=token)
    return response.get("events", [])


def build_market_requests(
    *,
    fixture: dict[str, Any],
    schedule: dict[str, Any],
    oracle_address: str,
    image_url: str | None,
    publish_mode: str,
    only_match_numbers: set[int],
    include_outright: bool,
) -> list[dict[str, Any]]:
    generation = fixture["generation"]
    contenders = fixture["contenders"]
    schedule_index = build_schedule_index(schedule)
    requests: list[dict[str, Any]] = []

    if include_outright and not only_match_numbers:
        final_match = schedule_index[104]
        tournament_start = min(
            request["event"]["starts_at"]
            for request in schedule["requests"]
            if request["event"].get("starts_at")
        )
        requests.append(
            build_market_request(
                title="Who will win the 2026 FIFA World Cup?",
                slug="fifa-world-cup-2026-outright-winner",
                summary=(
                    "Top 20 pre-tournament contenders plus Any Other Nation for the outright "
                    "World Cup winner."
                ),
                rules=(
                    "Resolves to the country officially declared champion of the 2026 FIFA World Cup. "
                    "If a country outside the named outcomes wins the tournament, Any Other Nation "
                    "resolves as the winning outcome."
                ),
                context=(
                    "Named outcomes are ordered using Goldman Sachs pre-tournament winner "
                    "probabilities published on May 29, 2026. Those probabilities inform ordering "
                    "only; resolution uses FIFA's official tournament result."
                ),
                additional_context=build_probability_context(
                    contenders,
                    "winner_pct",
                    "win the World Cup",
                    fixture["source"]["name"],
                    fixture["source"]["published_at"],
                    generation["other_outcome_label"],
                ),
                starts_at=tournament_start,
                sort_at=tournament_start,
                end_time=final_match["starts_at"],
                outcomes=ordered_outcomes(contenders, "winner_pct", generation["other_outcome_label"]),
                tag_slugs=generation["base_tag_slugs"] + ["outright", "winner"],
                image_url=image_url,
                category_slug=generation["category_slug"],
                subcategory_slug=generation["subcategory_slug"],
                resolution_sources=generation["resolution_sources"],
                oracle_address=oracle_address,
                publish_mode=publish_mode,
                featured=True,
            )
        )

    for match_number in generation["knockout_match_numbers"]:
        if only_match_numbers and match_number not in only_match_numbers:
            continue
        if match_number == 103 and not generation.get("include_third_place_match", False):
            continue

        fixture_match = schedule_index[match_number]
        probability_field = stage_probability_field(match_number, fixture_match["round_name"])
        probability_label = probability_target_label(probability_field)
        title = match_market_title(match_number, fixture_match["round_name"])
        slug = match_market_slug(match_number, fixture_match["round_name"])
        rules = match_market_rules(match_number, fixture_match["round_name"])
        summary = (
            f"Official knockout fixture: {fixture_match['fixture_label']}. "
            f"Top 20 pre-tournament contenders plus {generation['other_outcome_label']}."
        )
        context = (
            f"Current FIFA schedule label: {fixture_match['fixture_label']}. "
            f"Named outcomes are ordered using pre-tournament probabilities for teams to {probability_label}."
        )
        additional_context = build_probability_context(
            contenders,
            probability_field,
            probability_label,
            fixture["source"]["name"],
            fixture["source"]["published_at"],
            generation["other_outcome_label"],
        )
        tag_slugs = generation["base_tag_slugs"] + [
            "knockout",
            normalize_tag(fixture_match["round_name"]),
            f"match-{match_number:03d}",
        ]

        requests.append(
            build_market_request(
                title=title,
                slug=slug,
                summary=summary,
                rules=rules,
                context=context,
                additional_context=additional_context,
                starts_at=fixture_match["starts_at"],
                sort_at=fixture_match["starts_at"],
                end_time=fixture_match["starts_at"],
                outcomes=ordered_outcomes(
                    contenders,
                    probability_field,
                    generation["other_outcome_label"],
                ),
                tag_slugs=tag_slugs,
                image_url=image_url,
                category_slug=generation["category_slug"],
                subcategory_slug=generation["subcategory_slug"],
                resolution_sources=generation["resolution_sources"],
                oracle_address=oracle_address,
                publish_mode=publish_mode,
                featured=match_number in {101, 102, 103, 104},
            )
        )

    return requests


def build_schedule_index(schedule: dict[str, Any]) -> dict[int, dict[str, str]]:
    index: dict[int, dict[str, str]] = {}
    for request in schedule["requests"]:
        matchup = request["event"].get("matchup") or {}
        fixture_id = matchup.get("fixture_id") or ""
        if not fixture_id.startswith("fifa-world-cup-2026-match-"):
            continue
        match_number = int(fixture_id.rsplit("-", 1)[1])
        index[match_number] = {
            "title": request["event"]["title"],
            "starts_at": request["event"]["starts_at"],
            "round_name": matchup.get("round_name") or "Knockout",
            "fixture_label": request["event"]["title"],
        }
    return index


def stage_probability_field(match_number: int, round_name: str) -> str:
    if round_name == "Round of 32":
        return "round_of_16_pct"
    if round_name == "Round of 16":
        return "quarterfinal_pct"
    if round_name == "Quarter-final":
        return "semifinal_pct"
    if round_name == "Semi-final":
        return "final_pct"
    if round_name == "Third-place play-off":
        return "semifinal_pct"
    if match_number == 104 or round_name == "Final":
        return "winner_pct"
    raise ValueError(f"unsupported knockout round {round_name} for match {match_number}")


def probability_target_label(field_name: str) -> str:
    labels = {
        "round_of_16_pct": "reach the Round of 16",
        "quarterfinal_pct": "reach the quarter-finals",
        "semifinal_pct": "reach the semi-finals",
        "final_pct": "reach the final",
        "winner_pct": "win the World Cup",
    }
    return labels[field_name]


def ordered_outcomes(
    contenders: list[dict[str, Any]],
    field_name: str,
    other_outcome_label: str,
) -> list[str]:
    named = sorted(
        contenders,
        key=lambda contender: (-float(contender[field_name]), contender["name"]),
    )
    return [contender["name"] for contender in named] + [other_outcome_label]


def build_probability_context(
    contenders: list[dict[str, Any]],
    field_name: str,
    target_label: str,
    source_name: str,
    published_at: str,
    other_outcome_label: str,
) -> str:
    ordered = sorted(
        contenders,
        key=lambda contender: (-float(contender[field_name]), contender["name"]),
    )
    probabilities = ", ".join(
        f"{contender['name']} {float(contender[field_name]):.1f}%"
        for contender in ordered
    )
    return (
        f"{source_name} ({published_at}) ranked the named outcomes by probability to {target_label}: "
        f"{probabilities}. {other_outcome_label} resolves if any unlisted country wins the relevant "
        "match or tournament outcome."
    )


def match_market_title(match_number: int, round_name: str) -> str:
    if round_name == "Round of 32":
        return f"Who will win FIFA World Cup Match {match_number:03d} and reach the Round of 16?"
    if round_name == "Round of 16":
        return f"Who will win FIFA World Cup Match {match_number:03d} and reach the quarter-finals?"
    if round_name == "Quarter-final":
        return f"Who will win FIFA World Cup Match {match_number:03d} and reach the semi-finals?"
    if round_name == "Semi-final":
        return f"Who will win FIFA World Cup Match {match_number:03d} and reach the final?"
    if round_name == "Third-place play-off":
        return f"Who will win FIFA World Cup Match {match_number:03d} and finish third?"
    if round_name == "Final":
        return f"Who will win the FIFA World Cup Final (Match {match_number:03d})?"
    raise ValueError(f"unsupported knockout round {round_name}")


def match_market_slug(match_number: int, round_name: str) -> str:
    if round_name == "Round of 32":
        suffix = "to-round-of-16"
    elif round_name == "Round of 16":
        suffix = "to-quarter-finals"
    elif round_name == "Quarter-final":
        suffix = "to-semi-finals"
    elif round_name == "Semi-final":
        suffix = "to-final"
    elif round_name == "Third-place play-off":
        suffix = "third-place-playoff-winner"
    elif round_name == "Final":
        suffix = "final-winner"
    else:
        raise ValueError(f"unsupported knockout round {round_name}")

    return f"fifa-world-cup-2026-match-{match_number:03d}-{suffix}"


def match_market_rules(match_number: int, round_name: str) -> str:
    if round_name == "Third-place play-off":
        stage_copy = "wins the official third-place play-off and is credited with third place"
    elif round_name == "Final":
        stage_copy = "wins the official FIFA World Cup Final and is declared tournament champion"
    elif round_name == "Semi-final":
        stage_copy = "wins the official semi-final and advances to the final"
    elif round_name == "Quarter-final":
        stage_copy = "wins the official quarter-final and advances to the semi-finals"
    elif round_name == "Round of 16":
        stage_copy = "wins the official Round of 16 match and advances to the quarter-finals"
    elif round_name == "Round of 32":
        stage_copy = "wins the official Round of 32 match and advances to the Round of 16"
    else:
        raise ValueError(f"unsupported knockout round {round_name}")

    return (
        f"Resolves to the country that {stage_copy} for Match {match_number:03d}. "
        "If a country outside the named outcomes wins the relevant match, Any Other Nation "
        "resolves as the winning outcome. Official FIFA results, including extra time and "
        "penalty shoot-outs where applicable, determine settlement."
    )


def normalize_tag(value: str) -> str:
    return (
        value.strip()
        .lower()
        .replace(" ", "-")
        .replace("/", "-")
        .replace("--", "-")
    )


def build_market_request(
    *,
    title: str,
    slug: str,
    summary: str,
    rules: str,
    context: str,
    additional_context: str,
    starts_at: str,
    sort_at: str,
    end_time: str,
    outcomes: list[str],
    tag_slugs: list[str],
    image_url: str | None,
    category_slug: str,
    subcategory_slug: str,
    resolution_sources: list[str],
    oracle_address: str,
    publish_mode: str,
    featured: bool,
) -> dict[str, Any]:
    return {
        "market": {
            "title": title,
            "slug": slug,
            "category_slug": category_slug,
            "subcategory_slug": subcategory_slug,
            "tag_slugs": dedupe(tag_slugs),
            "image_url": image_url,
            "summary": summary,
            "rules": rules,
            "context": context,
            "additional_context": additional_context,
            "resolution_sources": resolution_sources,
            "resolution_timezone": DEFAULT_RESOLUTION_TIMEZONE,
            "starts_at": starts_at,
            "sort_at": sort_at,
            "end_time": end_time,
            "outcomes": outcomes,
            "featured": featured,
            "breaking": False,
            "searchable": True,
            "visible": True,
            "hide_resolved_by_default": True,
        },
        "chain": {
            "oracle_address": oracle_address,
            "neg_risk": False,
        },
        "publish": {
            "mode": publish_mode,
        },
    }


def dedupe(items: list[str]) -> list[str]:
    seen: set[str] = set()
    deduped: list[str] = []
    for item in items:
        if item in seen:
            continue
        seen.add(item)
        deduped.append(item)
    return deduped


if __name__ == "__main__":
    raise SystemExit(main())
