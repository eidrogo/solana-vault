use anchor_lang::prelude::*;
use anchor_spl::associated_token::AssociatedToken;
use anchor_spl::token::{self, Mint, MintTo, Token, TokenAccount, Transfer};

declare_id!("8Q9J5G2mYkG2Q9o9o1gD5kQ3K1J2mWwq3J7rVx7c1F9A");

#[program]
pub mod vault {
    use super::*;

    pub fn initialize_vault(ctx: Context<InitializeVault>, invest_authority: Pubkey) -> Result<()> {
        let decimals = ctx.accounts.asset_mint.decimals;

        // Record vault state
        let vault = &mut ctx.accounts.vault;
        vault.version = 1;
        vault.asset_mint = ctx.accounts.asset_mint.key();
        vault.share_mint = ctx.accounts.share_mint.key();
        vault.vault_signer_bump = *ctx.bumps.get("vault_signer").unwrap();
        vault.invest_authority = invest_authority;
        vault.total_assets = 0;
        vault.decimals = decimals;

        Ok(())
    }

    pub fn deposit(ctx: Context<Deposit>, amount: u64) -> Result<()> {
        require!(amount > 0, VaultError::ZeroAmount);

        let vault = &mut ctx.accounts.vault;
        // Compute shares per ERC-4626-style math (floor rounding)
        let supply: u64 = ctx.accounts.share_mint.supply;
        let assets: u64 = vault.total_assets;
        let shares: u64 = if supply == 0 || assets == 0 {
            amount
        } else {
            ((amount as u128) * (supply as u128) / (assets as u128)) as u64
        };
        require!(shares > 0, VaultError::ZeroShares);

        // Transfer user's assets into the vault's asset ATA
        let cpi_accounts = Transfer {
            from: ctx.accounts.user_asset_ata.to_account_info(),
            to: ctx.accounts.vault_asset_ata.to_account_info(),
            authority: ctx.accounts.depositor.to_account_info(),
        };
        let cpi_ctx = CpiContext::new(ctx.accounts.token_program.to_account_info(), cpi_accounts);
        token::transfer(cpi_ctx, amount)?;

        // Mint vault shares to the user with PDA signer
        let vault_key = vault.key();
        let signer_seeds: &[&[u8]] = &[
            b"signer",
            vault_key.as_ref(),
            &[vault.vault_signer_bump],
        ];
        let cpi_accounts = MintTo {
            mint: ctx.accounts.share_mint.to_account_info(),
            to: ctx.accounts.user_share_ata.to_account_info(),
            authority: ctx.accounts.vault_signer.to_account_info(),
        };
        let cpi_ctx = CpiContext::new_with_signer(
            ctx.accounts.token_program.to_account_info(),
            cpi_accounts,
            &[signer_seeds],
        );
        token::mint_to(cpi_ctx, shares)?;

        // Update accounting
        vault.total_assets = vault
            .total_assets
            .checked_add(amount)
            .ok_or(VaultError::MathOverflow)?;

        Ok(())
    }

    pub fn invest_via_cpi(ctx: Context<InvestViaCpi>, amount: u64) -> Result<()> {
        require!(amount > 0, VaultError::ZeroAmount);
        require_keys_eq!(
            ctx.accounts.invest_authority.key(),
            ctx.accounts.vault.invest_authority,
            VaultError::Unauthorized
        );

        // First transfer assets from the vault's ATA to the provided strategy token account
        let vault = &ctx.accounts.vault;
        let signer_seeds: &[&[u8]] = &[
            b"signer",
            vault.key().as_ref(),
            &[vault.vault_signer_bump],
        ];

        let transfer_accounts = Transfer {
            from: ctx.accounts.vault_asset_ata.to_account_info(),
            to: ctx.accounts.strategy_token_account.to_account_info(),
            authority: ctx.accounts.vault_signer.to_account_info(),
        };
        let transfer_ctx = CpiContext::new_with_signer(
            ctx.accounts.token_program.to_account_info(),
            transfer_accounts,
            &[signer_seeds],
        );
        token::transfer(transfer_ctx, amount)?;

        // Then CPI into the mock strategy to register stake with PDA signer
        let cpi_accounts = mock_strategy::cpi::accounts::StakeVaultAssets {
            state: ctx.accounts.strategy_state.to_account_info(),
            authority: ctx.accounts.vault_signer.to_account_info(),
        };
        let cpi_ctx = CpiContext::new_with_signer(
            ctx.accounts.strategy_program.to_account_info(),
            cpi_accounts,
            &[signer_seeds],
        );
        mock_strategy::cpi::stake_vault_assets(cpi_ctx, amount)?;

        // Note: vault.total_assets stays unchanged (managed assets assumption)
        Ok(())
    }
}

#[derive(Accounts)]
pub struct InitializeVault<'info> {
    #[account(mut)]
    pub payer: Signer<'info>,

    pub asset_mint: Account<'info, Mint>,

    #[account(
        init,
        payer = payer,
        seeds = [b"vault", asset_mint.key().as_ref()],
        bump,
        space = 8 + Vault::SIZE,
    )]
    pub vault: Account<'info, Vault>,

    // Mint is created as PDA and initialized with same decimals as asset mint
    #[account(
        init,
        payer = payer,
        seeds = [b"share_mint", vault.key().as_ref()],
        bump,
        mint::decimals = asset_mint.decimals,
        mint::authority = vault_signer,
    )]
    pub share_mint: Account<'info, Mint>,

    /// CHECK: PDA that signs for minting and vault transfers
    #[account(seeds = [b"signer", vault.key().as_ref()], bump)]
    pub vault_signer: UncheckedAccount<'info>,

    #[account(
        init,
        payer = payer,
        associated_token::mint = asset_mint,
        associated_token::authority = vault_signer,
    )]
    pub vault_asset_ata: Account<'info, TokenAccount>,

    pub system_program: Program<'info, System>,
    pub token_program: Program<'info, Token>,
    pub associated_token_program: Program<'info, AssociatedToken>,
}

#[derive(Accounts)]
pub struct Deposit<'info> {
    pub depositor: Signer<'info>,

    pub asset_mint: Account<'info, Mint>,
    #[account(mut, seeds = [b"vault", asset_mint.key().as_ref()], bump)]
    pub vault: Account<'info, Vault>,

    #[account(mut, address = vault.share_mint)]
    pub share_mint: Account<'info, Mint>,

    /// CHECK: PDA signer for minting and transfers
    #[account(seeds = [b"signer", vault.key().as_ref()], bump = vault.vault_signer_bump)]
    pub vault_signer: UncheckedAccount<'info>,

    #[account(mut, associated_token::mint = asset_mint, associated_token::authority = depositor)]
    pub user_asset_ata: Account<'info, TokenAccount>,

    #[account(mut, associated_token::mint = asset_mint, associated_token::authority = vault_signer)]
    pub vault_asset_ata: Account<'info, TokenAccount>,

    #[account(
        init_if_needed,
        payer = depositor,
        associated_token::mint = share_mint,
        associated_token::authority = depositor,
    )]
    pub user_share_ata: Account<'info, TokenAccount>,

    pub system_program: Program<'info, System>,
    pub token_program: Program<'info, Token>,
    pub associated_token_program: Program<'info, AssociatedToken>,
}

#[derive(Accounts)]
pub struct InvestViaCpi<'info> {
    pub invest_authority: Signer<'info>,

    pub asset_mint: Account<'info, Mint>,

    #[account(mut, seeds = [b"vault", asset_mint.key().as_ref()], bump)]
    pub vault: Account<'info, Vault>,

    /// CHECK: PDA signer for vault operations
    #[account(seeds = [b"signer", vault.key().as_ref()], bump = vault.vault_signer_bump)]
    pub vault_signer: UncheckedAccount<'info>,

    #[account(mut, associated_token::mint = asset_mint, associated_token::authority = vault_signer)]
    pub vault_asset_ata: Account<'info, TokenAccount>,

    #[account(mut)]
    pub strategy_state: Account<'info, mock_strategy::StrategyState>,

    #[account(mut, token::mint = asset_mint)]
    pub strategy_token_account: Account<'info, TokenAccount>,

    pub strategy_program: Program<'info, mock_strategy::program::MockStrategy>,

    pub token_program: Program<'info, Token>,
}

#[account]
pub struct Vault {
    pub version: u8,
    pub asset_mint: Pubkey,
    pub share_mint: Pubkey,
    pub vault_signer_bump: u8,
    pub invest_authority: Pubkey,
    pub total_assets: u64,
    pub decimals: u8,
}

impl Vault {
    pub const SIZE: usize = 1 + 32 + 32 + 1 + 32 + 8 + 1;
}

#[error_code]
pub enum VaultError {
    #[msg("Amount must be greater than zero")] 
    ZeroAmount,
    #[msg("Resulting shares would be zero")] 
    ZeroShares,
    #[msg("Unauthorized caller")] 
    Unauthorized,
    #[msg("Math overflow")] 
    MathOverflow,
}


