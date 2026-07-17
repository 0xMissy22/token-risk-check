# token-risk-check

A **ZeroClaw tool plugin** that checks Solana token safety in real time. Returns a GREEN/AMBER/RED risk level with human-readable reasons.

## What it does

Given a SPL token mint address, it:

1. **Fetches on-chain mint data** via Solana JSON-RPC (getAccountInfo, getTokenLargestAccounts, getTokenSupply)
2. **Checks mint authority** — is supply revocable?
3. **Checks freeze authority** — can accounts be frozen?
4. **Parses Token-2022 extensions** — transfer hooks, transfer fees, permanent delegate, non-transferable flags
5. **Measures holder concentration** — top 10 holders' share of total supply
6. **Returns a risk report** — GREEN (safe), AMBER (caution), RED (danger) with reasons

## Why this plugin exists

Every other plugin that interacts with tokens is safer with this one running first. An agent about to swap, transfer, or accept a token should know whether that token can be rug-pulled via mint authority, frozen via freeze authority, or drained via permanent delegate.

The bounty description says it best: *"This plugin makes every other plugin safer; we'd like it to exist most of all."*

## Custody tier

**T0 (Read-only).** No private keys. No transactions. No state changes. Pure RPC reads.

## Configuration

| Key | Default | Description |
|-----|---------|-------------|
| `rpc_url` | `https://api.mainnet-beta.solana.com` | Solana RPC endpoint |
| `max_holder_pct` | `30.0` | Threshold for "high concentration" warning |

## Risk assessment logic

| Signal | GREEN | AMBER | RED |
|--------|-------|-------|-----|
| Mint authority | Revoked | — | Active |
| Freeze authority | Revoked | — | Active |
| Transfer hook | None | Active | — |
| Transfer fee | None | — | Enabled |
| Permanent delegate | None | — | Enabled |
| Non-transferable | None | — | Enabled |
| Top holder % | < 30% | 30-80% | > 80% |

**Overall:** Any RED signal → RED. Any warning → AMBER. All clear → GREEN.

## Example output

```
[RED] ScamCoin (SCAM) — FakeMintAddress11111111111111111111111111111111
Reasons:
  - Mint authority is NOT revoked (Auth111...) — supply can be inflated at will
  - Token-2022 permanent delegate — delegate can transfer/burn ANY holder's tokens
Details:
  mint_authority: Auth111...
  freeze_authority: REVOKED (safe)
  token_standard: Token-2022
  permanent_delegate: ENABLED
  holder_count: 42
  top_holders_pct: 85.3%
```

## Architecture

```
src/
  lib.rs        — WASM component glue (thin, #[cfg(target_family = "wasm")])
  risk.rs       — Pure risk assessment logic (no wasm, fully unit-testable)
  rpc.rs        — Solana RPC client (waki HTTP)
wit/v0/         — ZeroClaw WIT contract (copied from upstream)
manifest.toml   — Plugin manifest
```

**Pure core, thin shim.** All logic lives in `risk.rs` and `rpc.rs` with zero wasm imports. The component glue in `lib.rs` is ~60 lines that wire the pieces to the WIT exports. `cargo test` exercises everything natively.

## Build

```bash
# Host-run tests (no wasm toolchain needed)
cargo test

# Build WASM component
cargo build --release --target wasm32-wasip2
```

## Install

```bash
# Copy to ZeroClaw plugin directory
cp manifest.toml target/wasm32-wasip2/release/token-risk-check.wasm \
   ~/.zeroclaw/plugins/token-risk-check/

# Or use the plugin install command
zeroclaw plugin install ./manifest.toml ./target/wasm32-wasip2/release/token-risk-check.wasm
```

## Usage

```
> Check if EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v is safe before I swap
```

The model sees `token-risk-check` in its catalog and calls it automatically.
