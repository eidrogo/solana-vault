import * as anchor from "@coral-xyz/anchor";
import { Program } from "@coral-xyz/anchor";
import { Keypair, PublicKey, SystemProgram } from "@solana/web3.js";
import {
  createMint,
  getOrCreateAssociatedTokenAccount,
  getAssociatedTokenAddress,
  mintTo,
  TOKEN_PROGRAM_ID,
  ASSOCIATED_TOKEN_PROGRAM_ID,
} from "@solana/spl-token";

describe("minimal-tokenized-vault", () => {
  const provider = anchor.AnchorProvider.local();
  anchor.setProvider(provider);

  const connection = provider.connection;
  const wallet = provider.wallet as anchor.Wallet;

  // Workspace programs (Anchor auto-loads by name)
  const vaultProgram = anchor.workspace.Vault as Program<any>;
  const strategyProgram = anchor.workspace.MockStrategy as Program<any>;

  let assetMint: PublicKey;
  let userAssetAta: PublicKey;
  let userShareAta: PublicKey;

  let vaultPda: PublicKey;
  let vaultSignerPda: PublicKey;
  let shareMintPda: PublicKey;
  let vaultAssetAta: PublicKey;

  let strategyState: Keypair;
  let strategyTokenAccount: PublicKey;

  const DECIMALS = 6;

  it("sets up test mint and user balances", async () => {
    // Create underlying asset mint
    assetMint = await createMint(
      connection,
      wallet.payer,
      wallet.publicKey,
      null,
      DECIMALS
    );

    // User asset ATA and initial mint
    const userAsset = await getOrCreateAssociatedTokenAccount(
      connection,
      wallet.payer,
      assetMint,
      wallet.publicKey
    );
    userAssetAta = userAsset.address;

    await mintTo(
      connection,
      wallet.payer,
      assetMint,
      userAssetAta,
      wallet.publicKey,
      10_000_000_000n // 10,000 tokens with 6 decimals
    );
  });

  it("initializes the vault", async () => {
    // PDAs
    [vaultPda] = PublicKey.findProgramAddressSync(
      [Buffer.from("vault"), assetMint.toBuffer()],
      vaultProgram.programId
    );
    [vaultSignerPda] = PublicKey.findProgramAddressSync(
      [Buffer.from("signer"), vaultPda.toBuffer()],
      vaultProgram.programId
    );
    [shareMintPda] = PublicKey.findProgramAddressSync(
      [Buffer.from("share_mint"), vaultPda.toBuffer()],
      vaultProgram.programId
    );

    // Vault asset ATA (owner is PDA → allowOwnerOffCurve=true)
    vaultAssetAta = await getAssociatedTokenAddress(
      assetMint,
      vaultSignerPda,
      true
    );

    await vaultProgram.methods
      .initializeVault(wallet.publicKey) // invest_authority
      .accounts({
        payer: wallet.publicKey,
        assetMint,
        vault: vaultPda,
        shareMint: shareMintPda,
        vaultSigner: vaultSignerPda,
        vaultAssetAta,
        systemProgram: SystemProgram.programId,
        tokenProgram: TOKEN_PROGRAM_ID,
        associatedTokenProgram: ASSOCIATED_TOKEN_PROGRAM_ID,
      })
      .rpc();

    // Verify share mint decimals match asset
    const shareMintInfo = await connection.getParsedAccountInfo(shareMintPda);
    const decimals = (shareMintInfo.value?.data as any).parsed.info.decimals;
    if (decimals !== DECIMALS) throw new Error("share mint decimals mismatch");
  });

  it("deposits assets and mints proportional shares", async () => {
    // Create user's share ATA lazily
    const shareAta = await getOrCreateAssociatedTokenAccount(
      connection,
      wallet.payer,
      shareMintPda,
      wallet.publicKey
    );
    userShareAta = shareAta.address;

    // First deposit: 1:1 shares
    const deposit1 = new anchor.BN(1_000_000); // 1 token
    await vaultProgram.methods
      .deposit(deposit1)
      .accounts({
        depositor: wallet.publicKey,
        assetMint,
        vault: vaultPda,
        shareMint: shareMintPda,
        vaultSigner: vaultSignerPda,
        userAssetAta,
        vaultAssetAta,
        userShareAta,
        systemProgram: SystemProgram.programId,
        tokenProgram: TOKEN_PROGRAM_ID,
        associatedTokenProgram: ASSOCIATED_TOKEN_PROGRAM_ID,
      })
      .rpc();

    // Validate balances
    const vaultAssetAcc1 = await connection.getTokenAccountBalance(vaultAssetAta);
    const shareMintSupply1 = await connection.getTokenSupply(shareMintPda);
    if (Number(vaultAssetAcc1.value.amount) !== deposit1.toNumber()) throw new Error("vault assets mismatch");
    if (Number(shareMintSupply1.value.amount) !== deposit1.toNumber()) throw new Error("share supply mismatch");

    // Second deposit: proportional shares with floor rounding (still 1:1 here)
    const deposit2 = new anchor.BN(500_000);
    await vaultProgram.methods
      .deposit(deposit2)
      .accounts({
        depositor: wallet.publicKey,
        assetMint,
        vault: vaultPda,
        shareMint: shareMintPda,
        vaultSigner: vaultSignerPda,
        userAssetAta,
        vaultAssetAta,
        userShareAta,
        systemProgram: SystemProgram.programId,
        tokenProgram: TOKEN_PROGRAM_ID,
        associatedTokenProgram: ASSOCIATED_TOKEN_PROGRAM_ID,
      })
      .rpc();

    const vaultAssetAcc2 = await connection.getTokenAccountBalance(vaultAssetAta);
    const shareMintSupply2 = await connection.getTokenSupply(shareMintPda);
    if (Number(vaultAssetAcc2.value.amount) !== 1_500_000) throw new Error("vault assets mismatch after 2nd deposit");
    if (Number(shareMintSupply2.value.amount) !== 1_500_000) throw new Error("share supply mismatch after 2nd deposit");
  });

  it("invests via CPI to mock strategy (auth required)", async () => {
    // Initialize strategy
    strategyState = Keypair.generate();
    await strategyProgram.methods
      .initStrategy(vaultSignerPda)
      .accounts({
        payer: wallet.publicKey,
        state: strategyState.publicKey,
        systemProgram: SystemProgram.programId,
      })
      .signers([strategyState])
      .rpc();

    // Strategy token account to receive assets
    const strategyOwner = wallet.publicKey;
    const ata = await getOrCreateAssociatedTokenAccount(
      connection,
      wallet.payer,
      assetMint,
      strategyOwner
    );
    strategyTokenAccount = ata.address;

    // Invest - only invest_authority (wallet) can call
    const investAmount = new anchor.BN(400_000);
    await vaultProgram.methods
      .investViaCpi(investAmount)
      .accounts({
        investAuthority: wallet.publicKey,
        assetMint,
        vault: vaultPda,
        vaultSigner: vaultSignerPda,
        vaultAssetAta,
        strategyState: strategyState.publicKey,
        strategyTokenAccount,
        strategyProgram: strategyProgram.programId,
        tokenProgram: TOKEN_PROGRAM_ID,
      })
      .rpc();

    const vaultAssetAfter = await connection.getTokenAccountBalance(vaultAssetAta);
    const strategyAssetAfter = await connection.getTokenAccountBalance(strategyTokenAccount);
    if (Number(vaultAssetAfter.value.amount) !== 1_100_000) throw new Error("vault assets not reduced by invest amount");
    if (Number(strategyAssetAfter.value.amount) !== 400_000) throw new Error("strategy token not funded");

    // Verify strategy state incremented
    const acct = await strategyProgram.account.strategyState.fetch(strategyState.publicKey);
    if (!acct.totalStaked.eq(investAmount)) throw new Error("strategy stake not updated");
  });

  it("rejects zero deposit", async () => {
    await expect(
      vaultProgram.methods
        .deposit(new anchor.BN(0))
        .accounts({
          depositor: wallet.publicKey,
          assetMint,
          vault: vaultPda,
          shareMint: shareMintPda,
          vaultSigner: vaultSignerPda,
          userAssetAta,
          vaultAssetAta,
          userShareAta,
          systemProgram: SystemProgram.programId,
          tokenProgram: TOKEN_PROGRAM_ID,
          associatedTokenProgram: ASSOCIATED_TOKEN_PROGRAM_ID,
        })
        .rpc()
    ).rejects.toThrow();
  });
});


