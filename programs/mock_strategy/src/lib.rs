use anchor_lang::prelude::*;

declare_id!("9vW1e4dZQd8x2o3XGq6d2kWLm6oU7r1hJHq8pYxv7W5k");

#[program]
pub mod mock_strategy {
    use super::*;

    pub fn init_strategy(ctx: Context<InitStrategy>, authority: Pubkey) -> Result<()> {
        let state = &mut ctx.accounts.state;
        state.authority = authority;
        state.total_staked = 0;
        Ok(())
    }

    pub fn stake_vault_assets(ctx: Context<StakeVaultAssets>, amount: u64) -> Result<()> {
        require!(amount > 0, StrategyError::ZeroAmount);
        // Only the configured authority may stake (PDA from the vault should sign via CPI)
        require_keys_eq!(ctx.accounts.authority.key(), ctx.accounts.state.authority);
        require!(ctx.accounts.authority.is_signer, StrategyError::AuthorityNotSigner);

        let state = &mut ctx.accounts.state;
        state.total_staked = state
            .total_staked
            .checked_add(amount)
            .ok_or(StrategyError::MathOverflow)?;
        Ok(())
    }
}

#[derive(Accounts)]
pub struct InitStrategy<'info> {
    #[account(mut)]
    pub payer: Signer<'info>,
    #[account(init, payer = payer, space = 8 + StrategyState::SIZE)]
    pub state: Account<'info, StrategyState>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct StakeVaultAssets<'info> {
    #[account(mut)]
    pub state: Account<'info, StrategyState>,
    /// CHECK: Must equal configured authority and be a signer via PDA in CPI
    pub authority: Signer<'info>,
}

#[account]
pub struct StrategyState {
    pub authority: Pubkey,
    pub total_staked: u64,
}

impl StrategyState {
    pub const SIZE: usize = 32 + 8;
}

#[error_code]
pub enum StrategyError {
    #[msg("Amount must be greater than zero")]
    ZeroAmount,
    #[msg("Authority passed was not a signer")]
    AuthorityNotSigner,
    #[msg("Math overflow")]
    MathOverflow,
}


