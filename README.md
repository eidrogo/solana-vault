# Minimal Tokenized Vault (Deposit + Invest)

A small, production-minded Anchor workspace implementing a tokenized vault that:
- Accepts deposits of an SPL token
- Mints vault share tokens with ERC-4626-style math
- Allows an authorized account to invest assets into a third-party program via CPI (mocked)
- No withdraw/redeem included

Tooling: Anchor >= 0.31.1, Solana >= 1.18, anchor-spl for token ops.

## Repository Layout
- `Anchor.toml` – workspace and program IDs
- `Cargo.toml` – Rust workspace
- `programs/vault/` – vault program
- `programs/mock_strategy/` – mock strategy program (CPI target)
- `tests/vault.spec.ts` – end-to-end tests

## Design

### PDAs and Accounts
- `vault` (PDA): seeds `["vault", asset_mint]`
  - Fields: `version: u8`, `asset_mint: Pubkey`, `share_mint: Pubkey`, `vault_signer_bump: u8`, `invest_authority: Pubkey`, `total_assets: u64`, `decimals: u8`
- `vault_signer` (PDA): seeds `["signer", vault]`
  - Used as mint authority for `share_mint` and as owner of `vault_asset_ata`
- `share_mint` (PDA): seeds `["share_mint", vault]`
  - SPL Mint; `mint_authority = vault_signer`; `decimals = asset_mint.decimals`
- `vault_asset_ata`: Associated Token Account for `asset_mint`, authority = `vault_signer`

### Instructions
1) initialize_vault(invest_authority: Pubkey)
- Creates `vault` PDA, `share_mint` mint, and `vault_asset_ata` (ATA for `asset_mint`, authority = `vault_signer`).
- Sets `invest_authority` and copies `asset_mint.decimals`.

2) deposit(amount: u64)
- Transfers `amount` from user’s asset ATA to `vault_asset_ata`.
- Mints `shares` to user based on ERC-4626-style math.
- Updates `vault.total_assets += amount`.

3) invest_via_cpi(amount: u64)
- Only `invest_authority` may call.
- Transfers `amount` from `vault_asset_ata` to `strategy_token_account`.
- CPI to `mock_strategy::stake_vault_assets` signed by `vault_signer` PDA.
- `vault.total_assets` remains unchanged (managed assets assumption).

### Math (ERC-4626-style)
Let `supply = share_mint.supply`, `assets = vault.total_assets`.
- Initial deposit 1:1 when `supply == 0 || assets == 0` -> `shares = amount`.
- Else `shares = floor(amount * supply / assets)` using u128 intermediates.

### CPI Layout (Mock Strategy)
- `StrategyState` stores `authority: Pubkey` and `total_staked: u64`.
- `init_strategy(authority)` sets the expected authority (the vault’s `vault_signer`).
- `stake_vault_assets(amount)` requires `authority` to sign (PDA via seeds) and increments `total_staked`.

## How to Run

Prereqs:
- Solana CLI >= 1.18
- Anchor >= 0.31.1

Install JS deps:
```bash
npm install
```

Ensure program IDs are in sync (generates keypairs to match `declare_id!` and `Anchor.toml`):
```bash
anchor keys sync
```

Build and test:
```bash
anchor build
anchor test
```

Useful:
```bash
anchor keys list
```

If you see a program ID mismatch error, re-run `anchor keys sync`.

## Decimals Handling
- `share_mint.decimals = asset_mint.decimals` for intuitive 1:1 initial exchange.
- All arithmetic uses u128 intermediates to avoid overflow; on-chain amounts stored as u64.
- ERC-4626-style share calc floors the result; tiny deposits that would yield zero shares are rejected.

## Known Limitations
- No withdraw/redeem, no fees, no pausing, no rebalancing, no oracle.
- Single `invest_authority`; no strategy whitelist beyond destination program.
- `total_assets` assumes invested tokens retain 1:1 value (no PnL accounting).

## Notes
- This repo includes a `mock_strategy` program purely to demonstrate CPI.
- In production, separate authorization, slippage checks, and strategy selection/whitelisting should be added.


