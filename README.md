# Stoppage Backend

Rust backend for **Stoppage**, a World Cup-native prediction market on **X Layer**.

This service sits between the public frontend, the admin console, the database, and the deployed contract system. It is responsible for market APIs, sports event operations, trading flows, liquidity operations, portfolio views, and account abstraction integration.

## What this service does

- public market and event browsing
- market detail, quote, liquidity, trades, and orderbook APIs
- authenticated orders, positions, and portfolio APIs
- admin event and market creation flows
- sports match bundle generation
- matchup metadata and image updates
- market pricing and liquidity bootstrap
- background market operations and account abstraction support

## Key routes

- public market routes: `src/module/market/route.rs`
- authenticated order and portfolio routes: `src/module/order/route.rs`
- admin routes: `src/module/admin/route.rs`

## Local development

```bash
cargo run
```

## Tests

```bash
cargo test
```

## Migrations

```bash
sqlx migrate run
```

## Environment

Create `.env` from `.env.example` and configure:

- PostgreSQL connection
- JWT / auth values
- X Layer RPC and contract addresses
- account abstraction values
- optional upload / Filebase configuration

## Related repos

- Root submission overview: [`../README.md`](../README.md)
- Public frontend: [`../stoppagefrontend`](../stoppagefrontend)
- Admin console: [`../stoppageadminfrontend`](../stoppageadminfrontend)
- Contracts: [`../stoppagecontract`](../stoppagecontract)
