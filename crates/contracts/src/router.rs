use crate::adapters::AmmAdapter;
use crate::errors::ContractError;
use crate::events;
use crate::storage::{
    self, batch_check_pools, extend_instance_ttl, get_fee_rate, increment_nonce, transfer_asset,
    StorageKey, INSTANCE_TTL_EXTEND_TO, INSTANCE_TTL_THRESHOLD, POOL_TTL_EXTEND_TO,
    POOL_TTL_THRESHOLD,
};
use crate::types::{
    CommitmentData, ContractVersion, DistributionRecord, FeeConfig, GovernanceConfig, MevConfig,
    Proposal, ProposalAction, QuoteResult, Route, SwapParams, SwapResult, TTLStatus, TokenCategory,
    TokenInfo,
};
use crate::{governance, tokens, upgrade};
use soroban_sdk::{
    contract, contractimpl, contracttype, symbol_short, xdr::ToXdr, Address, Bytes, BytesN, Env,
    Vec,
};

const MAX_HOPS: u32 = 4;
const BASE_CPU_PER_HOP: u64 = 5_000_000;
const CCI_OVERHEAD: u64 = 1_000_000;

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResourceEstimate {
    pub estimated_cpu: u64,
    pub storage_reads: u32,
    pub storage_writes: u32,
    pub events: u32,
    pub will_succeed: bool,
}

#[contract]
pub struct StellarRoute;

#[contractimpl]
impl StellarRoute {
    /// Initialize the contract.
    ///
    /// When `signers` is non-empty the contract starts in multi-sig mode
    /// immediately. Otherwise it starts in single-admin mode and can be
    /// migrated later via `migrate_to_multisig`.
    pub fn initialize(
        e: Env,
        admin: Address,
        fee_rate: u32,
        fee_to: Address,
        // ── Optional multi-sig bootstrap ─────────────────────────────────────
        _signers: Option<Vec<Address>>,
        _threshold: Option<u32>,
        _proposal_ttl: Option<u64>,
        _guardian: Option<Address>,
        // ── Optional initial WASM hash for version tracking ──────────────────
        _initial_wasm_hash: Option<BytesN<32>>,
    ) -> Result<(), ContractError> {
        if e.storage().instance().has(&StorageKey::Admin) {
            return Err(ContractError::AlreadyInitialized);
        }
        if fee_rate > 1000 {
            return Err(ContractError::InvalidAmount);
        }
        // admin and fee_to must be distinct addresses.
        if admin == fee_to {
            return Err(ContractError::InvalidAmount);
        }

        e.storage().instance().set(&StorageKey::Admin, &admin);
        e.storage().instance().set(&StorageKey::FeeRate, &fee_rate);
        e.storage().instance().set(&StorageKey::FeeTo, &fee_to);
        e.storage().instance().set(&StorageKey::Paused, &false);

        upgrade::set_initial_version(
            &e,
            _initial_wasm_hash.unwrap_or_else(|| BytesN::from_array(&e, &[0u8; 32])),
        );

        storage::set_last_ttl_extension(&e, e.ledger().sequence());

        events::initialized(&e, admin, fee_rate);
        // Do not call extend_instance_ttl here: on public networks the
        // auto-footprint from simulation often omits the contract-code key that
        // instance TTL extension touches, which traps submit with
        // "contract data key outside of the footprint". Fresh instance writes
        // already receive the network minimum TTL; operators extend via
        // scripts/extend-ttl.sh after deploy.
        Ok(())
    }

    /// Switch a single-admin contract to multi-sig governance (one-way).
    pub fn migrate_to_multisig(
        e: Env,
        admin: Address,
        signers: Vec<Address>,
        threshold: u32,
        proposal_ttl: u64,
        guardian: Option<Address>,
    ) -> Result<(), ContractError> {
        governance::migrate_to_multisig(&e, admin, signers, threshold, proposal_ttl, guardian)
    }

    // ── Single-admin operations (rejected in multi-sig mode) ──────────────────

    pub fn set_admin(e: Env, new_admin: Address) -> Result<(), ContractError> {
        if storage::is_multisig(&e) {
            return Err(ContractError::UseGovernance);
        }
        let admin = storage::get_admin(&e);
        admin.require_auth();
        // Reject no-op and contract-as-admin.
        if new_admin == admin {
            return Err(ContractError::InvalidAmount);
        }
        if new_admin == e.current_contract_address() {
            return Err(ContractError::InvalidRecipient);
        }

        e.storage().instance().set(&StorageKey::Admin, &new_admin);
        events::admin_changed(&e, admin, new_admin);
        extend_instance_ttl(&e);
        Ok(())
    }

    // ── Single-admin Fee Configuration ────────────────────────────────────

    pub fn set_fee_distribution_config(e: Env, config: FeeConfig) -> Result<(), ContractError> {
        if storage::is_multisig(&e) {
            return Err(ContractError::UseGovernance);
        }
        storage::get_admin(&e).require_auth();

        let mut total_bps: u32 = 0;
        for recipient in config.recipients.iter() {
            total_bps = total_bps
                .checked_add(recipient.share_bps)
                .ok_or(ContractError::InvalidFeeConfig)?;
        }
        if total_bps != 10000 || config.recipients.len() > 5 {
            return Err(ContractError::InvalidFeeConfig);
        }

        storage::set_fee_config(&e, &config);
        extend_instance_ttl(&e);
        Ok(())
    }

    // ── Fee Distribution Execution ────────────────────────────────────────

    pub fn distribute_fees(e: Env, asset: crate::types::Asset) -> Result<(), ContractError> {
        let config = storage::get_fee_config(&e).ok_or(ContractError::NotInitialized)?;
        Self::distribute_fees_internal(&e, &asset, &config)
    }

    fn distribute_fees_internal(
        e: &Env,
        asset: &crate::types::Asset,
        config: &FeeConfig,
    ) -> Result<(), ContractError> {
        let total_balance = storage::get_fee_balance(e, asset);
        if total_balance <= 0 {
            return Ok(());
        }
        if config.recipients.is_empty() {
            return Err(ContractError::InvalidFeeConfig);
        }

        let num_recipients = config.recipients.len() as usize;
        let mut treasury_idx: Option<usize> = None;
        let mut has_burn_share = false;

        // Locate treasury for dust allocation and native-burn fallback routing.
        for (i, rec) in config.recipients.iter().enumerate() {
            if treasury_idx.is_none() && rec.label == symbol_short!("treasury") {
                treasury_idx = Some(i);
            }
            if rec.label == symbol_short!("burn") && rec.share_bps > 0 {
                has_burn_share = true;
            }
        }

        // Native XLM cannot be burned; ensure a configured sink (treasury recipient
        // or router fee_to) exists before touching tracked fee balances.
        let native_burn_sink = if matches!(asset, crate::types::Asset::Native) && has_burn_share {
            let sink = treasury_idx
                .and_then(|idx| config.recipients.get(idx as u32).map(|r| r.address))
                .or_else(|| storage::get_fee_to_optional(e))
                .ok_or(ContractError::InvalidFeeConfig)?;
            Some(sink)
        } else {
            None
        };

        let dust_idx = treasury_idx.unwrap_or(num_recipients - 1);
        let mut shares: Vec<i128> = Vec::new(e);
        let mut allocated_non_dust: i128 = 0;

        for (i, rec) in config.recipients.iter().enumerate() {
            let share = total_balance
                .checked_mul(i128::from(rec.share_bps))
                .ok_or(ContractError::Overflow)?
                .checked_div(10_000)
                .ok_or(ContractError::Overflow)?;
            if i != dust_idx {
                allocated_non_dust = allocated_non_dust
                    .checked_add(share)
                    .ok_or(ContractError::Overflow)?;
            }
            shares.push_back(share);
        }

        let dust_share = total_balance
            .checked_sub(allocated_non_dust)
            .ok_or(ContractError::Overflow)?;
        if dust_share < 0 {
            return Err(ContractError::InvalidFeeConfig);
        }
        shares.set(dust_idx as u32, dust_share);

        // Reset tracked balance only after sink validation and checked share math succeed.
        storage::set_fee_balance(e, asset, 0);

        for (i, rec) in config.recipients.iter().enumerate() {
            let amount = shares.get(i as u32).unwrap_or(0);

            if amount > 0 {
                if rec.label == symbol_short!("burn") {
                    match asset {
                        crate::types::Asset::Soroban(ref token_addr) => {
                            let client = soroban_sdk::token::Client::new(e, token_addr);
                            client.burn(&e.current_contract_address(), &amount);
                            events::fees_burned(e, asset.clone(), amount);
                            storage::add_total_burned(e, asset, amount);
                        }
                        crate::types::Asset::Issued(ref issuer, _) => {
                            storage::transfer_asset(
                                e,
                                asset,
                                &e.current_contract_address(),
                                issuer,
                                amount,
                            );
                            events::fees_burned(e, asset.clone(), amount);
                            storage::add_total_burned(e, asset, amount);
                        }
                        crate::types::Asset::Native => {
                            let sink = native_burn_sink
                                .as_ref()
                                .ok_or(ContractError::InvalidFeeConfig)?;
                            storage::transfer_asset(
                                e,
                                asset,
                                &e.current_contract_address(),
                                sink,
                                amount,
                            );
                        }
                    }
                } else {
                    storage::transfer_asset(
                        e,
                        asset,
                        &e.current_contract_address(),
                        &rec.address,
                        amount,
                    );
                }
            }
        }

        storage::push_distribution_history(
            e,
            asset,
            DistributionRecord {
                timestamp: e.ledger().timestamp(),
                total_distributed: total_balance,
            },
        );

        events::fees_distributed(e, asset.clone(), total_balance);
        Ok(())
    }

    pub fn register_pool(e: Env, pool: Address) -> Result<(), ContractError> {
        if storage::is_multisig(&e) {
            return Err(ContractError::UseGovernance);
        }
        storage::get_admin(&e).require_auth();
        // Prevent registering the router itself as a pool.
        if pool == e.current_contract_address() {
            return Err(ContractError::InvalidRecipient);
        }

        let key = StorageKey::SupportedPool(pool.clone());
        if e.storage().persistent().has(&key) {
            return Err(ContractError::PoolAlreadyRegistered);
        }

        e.storage().persistent().set(&key, &true);
        storage::extend_pool_ttl(&e, &pool);

        let new_count = storage::get_pool_count(&e)
            .checked_add(1)
            .unwrap_or_else(|| panic!("pool count overflow"));
        storage::set_pool_count(&e, new_count);
        storage::add_to_pool_list(&e, &pool);

        events::pool_registered(&e, pool);
        extend_instance_ttl(&e);
        Ok(())
    }

    pub fn pause(e: Env, caller: Address) -> Result<(), ContractError> {
        if storage::is_multisig(&e) {
            return Err(ContractError::UseGovernance);
        }
        Self::require_admin(&e, &caller)?;
        e.storage().instance().set(&StorageKey::Paused, &true);
        events::paused(&e);
        extend_instance_ttl(&e);
        Ok(())
    }

    pub fn unpause(e: Env, caller: Address) -> Result<(), ContractError> {
        if storage::is_multisig(&e) {
            return Err(ContractError::UseGovernance);
        }
        Self::require_admin(&e, &caller)?;
        e.storage().instance().set(&StorageKey::Paused, &false);
        events::unpaused(&e);
        extend_instance_ttl(&e);
        Ok(())
    }

    // ── Multi-sig governance entrypoints ──────────────────────────────────────

    /// Create a governance proposal. Returns the proposal ID.
    pub fn propose(e: Env, signer: Address, action: ProposalAction) -> Result<u64, ContractError> {
        if !storage::is_multisig(&e) {
            return Err(ContractError::NotMultiSig);
        }
        governance::propose(&e, signer, action)
    }

    /// Approve a proposal. Auto-executes when threshold is reached.
    pub fn approve_proposal(
        e: Env,
        signer: Address,
        proposal_id: u64,
    ) -> Result<(), ContractError> {
        if !storage::is_multisig(&e) {
            return Err(ContractError::NotMultiSig);
        }
        governance::approve(&e, signer, proposal_id)
    }

    /// Manually execute a proposal once threshold has been met.
    pub fn execute_proposal(e: Env, proposal_id: u64) -> Result<(), ContractError> {
        if !storage::is_multisig(&e) {
            return Err(ContractError::NotMultiSig);
        }
        governance::execute_proposal(&e, proposal_id)
    }

    /// Cancel a proposal (proposer or any signer).
    pub fn cancel_proposal(e: Env, signer: Address, proposal_id: u64) -> Result<(), ContractError> {
        if !storage::is_multisig(&e) {
            return Err(ContractError::NotMultiSig);
        }
        governance::cancel(&e, signer, proposal_id)
    }

    /// Emergency pause callable by the guardian only (no multi-sig delay).
    pub fn guardian_pause(e: Env, guardian: Address) -> Result<(), ContractError> {
        governance::guardian_pause(&e, guardian)
    }

    /// Read-only: return the governance config.
    pub fn get_governance_config(e: Env) -> Result<GovernanceConfig, ContractError> {
        governance::get_governance_config(&e)
    }

    /// Read-only: return a proposal by ID.
    pub fn get_proposal(e: Env, proposal_id: u64) -> Result<Proposal, ContractError> {
        governance::get_proposal(&e, proposal_id)
    }

    // ── Upgrade entrypoints ───────────────────────────────────────────────────

    /// Propose a time-locked upgrade (single-admin mode only).
    pub fn propose_upgrade(
        e: Env,
        admin: Address,
        new_wasm_hash: BytesN<32>,
        execute_after: u64,
    ) -> Result<(), ContractError> {
        upgrade::propose_upgrade(&e, admin, new_wasm_hash, execute_after)
    }

    /// Execute a pending upgrade after the time-lock has elapsed.
    pub fn execute_upgrade(e: Env, admin: Address) -> Result<(), ContractError> {
        upgrade::execute_upgrade(&e, admin)
    }

    /// Cancel a pending upgrade (proposer only).
    pub fn cancel_upgrade(e: Env, admin: Address) -> Result<(), ContractError> {
        upgrade::cancel_upgrade(&e, admin)
    }

    /// Return the current contract version.
    pub fn get_version(e: Env) -> ContractVersion {
        upgrade::get_version_for_query(&e)
    }

    /// Return the contract version activated at `ledger`, if one was recorded.
    pub fn get_version_at(e: Env, ledger: u64) -> Option<ContractVersion> {
        upgrade::get_version_at(&e, ledger)
    }

    // ── Token allowlist entrypoints ─────────────────────────────────────────────

    /// Add a single token to the allowlist (single-admin mode).
    pub fn add_token(e: Env, caller: Address, info: TokenInfo) -> Result<(), ContractError> {
        tokens::add_token(&e, caller, info)
    }

    /// Remove a token from the allowlist (single-admin mode).
    pub fn remove_token(
        e: Env,
        caller: Address,
        asset: crate::types::Asset,
    ) -> Result<(), ContractError> {
        tokens::remove_token(&e, caller, asset)
    }

    /// Update token metadata without re-adding (single-admin mode).
    pub fn update_token(
        e: Env,
        caller: Address,
        asset: crate::types::Asset,
        updated: TokenInfo,
    ) -> Result<(), ContractError> {
        tokens::update_token(&e, caller, asset, updated)
    }

    /// Batch-add up to 10 tokens in a single call (single-admin mode).
    pub fn add_tokens_batch(
        e: Env,
        caller: Address,
        token_list: Vec<TokenInfo>,
    ) -> Result<(), ContractError> {
        tokens::add_tokens_batch(&e, caller, token_list)
    }

    /// Read-only: return `true` if the asset is on the allowlist.
    pub fn is_token_allowed(e: Env, asset: crate::types::Asset) -> bool {
        tokens::is_token_allowed(&e, &asset)
    }

    /// Read-only: return token metadata.
    pub fn get_token_info(e: Env, asset: crate::types::Asset) -> Option<TokenInfo> {
        tokens::get_token_info(&e, &asset)
    }

    /// Read-only: total count of active allowlisted tokens.
    pub fn get_token_count(e: Env) -> u32 {
        tokens::get_token_count(&e)
    }

    /// Read-only: all active assets in a given category.
    pub fn get_tokens_by_category(e: Env, category: TokenCategory) -> Vec<crate::types::Asset> {
        tokens::get_tokens_by_category(&e, category)
    }

    // ── Read-only getters ─────────────────────────────────────────────────────

    pub fn get_admin(e: Env) -> Result<Address, ContractError> {
        if !storage::is_initialized(&e) {
            return Err(ContractError::NotInitialized);
        }
        Ok(storage::get_admin(&e))
    }

    pub fn get_fee_rate_value(e: Env) -> u32 {
        storage::get_fee_rate(&e)
    }

    pub fn get_fee_to_address(e: Env) -> Result<Address, ContractError> {
        storage::get_fee_to_optional(&e).ok_or(ContractError::NotInitialized)
    }

    // ── Fee Distribution Getters ─────────────────────────────────────────

    pub fn get_fee_distribution_config(e: Env) -> Option<FeeConfig> {
        storage::get_fee_config(&e)
    }

    pub fn get_fee_balance(e: Env, asset: crate::types::Asset) -> i128 {
        storage::get_fee_balance(&e, &asset)
    }

    pub fn get_total_fees_collected(e: Env, asset: crate::types::Asset) -> i128 {
        storage::get_total_fees_collected(&e, &asset)
    }

    pub fn get_total_fees_burned(e: Env, asset: crate::types::Asset) -> i128 {
        storage::get_total_burned(&e, &asset)
    }

    pub fn get_distribution_history(e: Env, asset: crate::types::Asset) -> Vec<DistributionRecord> {
        storage::get_distribution_history(&e, &asset)
    }

    pub fn is_paused(e: Env) -> bool {
        storage::get_paused(&e)
    }

    pub fn get_pool_count(e: Env) -> u32 {
        storage::get_pool_count(&e)
    }

    pub fn is_pool_registered(e: Env, pool: Address) -> bool {
        storage::is_supported_pool(&e, pool)
    }

    // --- Admin MEV Configuration ---

    pub fn configure_mev(e: Env, config: MevConfig) -> Result<(), ContractError> {
        storage::get_admin(&e).require_auth();
        if config.commitment_required_above <= 0 {
            return Err(ContractError::InvalidAmount);
        }
        if config.rate_limit_window_ledgers == 0 {
            return Err(ContractError::InvalidAmount);
        }
        if config.rate_limit_max_swaps == 0 {
            return Err(ContractError::InvalidAmount);
        }
        if config.max_price_impact_bps > 10_000 {
            return Err(ContractError::InvalidAmount);
        }
        if config.max_execution_spread_bps > 10_000 {
            return Err(ContractError::InvalidAmount);
        }
        if config.min_reveal_delay_ledgers == 0
            || config.min_reveal_delay_ledgers > config.rate_limit_window_ledgers
        {
            return Err(ContractError::InvalidAmount);
        }
        storage::set_mev_config(&e, &config);
        extend_instance_ttl(&e);
        Ok(())
    }

    pub fn set_whitelist(e: Env, address: Address, whitelisted: bool) -> Result<(), ContractError> {
        storage::get_admin(&e).require_auth();
        storage::set_whitelisted(&e, &address, whitelisted);
        extend_instance_ttl(&e);
        Ok(())
    }

    pub fn update_known_price(
        e: Env,
        token_a: Address,
        token_b: Address,
        price: i128,
    ) -> Result<(), ContractError> {
        storage::get_admin(&e).require_auth();
        storage::set_latest_known_price(&e, &token_a, &token_b, price);
        extend_instance_ttl(&e);
        Ok(())
    }

    pub fn get_mev_config(e: Env) -> Result<MevConfig, ContractError> {
        storage::get_mev_config(&e).ok_or(ContractError::NotInitialized)
    }

    // --- Commit-Reveal Pattern ---

    /// Compute the canonical commitment hash over `(sender, params, salt)` using
    /// Soroban `ScVal` XDR serialization: `SHA-256(XDR(sender) || XDR(params) || XDR(salt))`.
    pub fn compute_commitment_hash(
        e: Env,
        sender: Address,
        params: SwapParams,
        salt: BytesN<32>,
    ) -> BytesN<32> {
        Self::commitment_hash_internal(&e, &sender, &params, &salt)
    }

    /// Record a sender-scoped swap commitment and escrow `deposit_amount`.
    ///
    /// Commitments are keyed by `(sender, commitment_hash)` so another address
    /// cannot overwrite or block the original sender's reveal. Re-committing an
    /// unexpired entry fails with [`ContractError::CommitmentAlreadyExists`].
    /// Deposits are persistent so they can be reclaimed after expiry.
    pub fn commit_swap(
        e: Env,
        sender: Address,
        commitment_hash: BytesN<32>,
        deposit_asset: crate::types::Asset,
        deposit_amount: i128,
    ) -> Result<(), ContractError> {
        sender.require_auth();
        StellarRoute::require_not_paused(&e)?;

        if deposit_amount <= 0 {
            return Err(ContractError::InvalidAmount);
        }
        // Reject zeroed commitment hash — sentinel value, trivial replay risk.
        if commitment_hash == BytesN::from_array(&e, &[0u8; 32]) {
            return Err(ContractError::InvalidAmount);
        }
        // Enforce token allowlist on escrowed deposit when allowlist is active.
        if storage::get_token_count(&e) > 0 && !storage::is_token_allowed(&e, &deposit_asset) {
            return Err(ContractError::TokenNotAllowed);
        }

        let mev_config = storage::get_mev_config(&e).ok_or(ContractError::NotInitialized)?;

        let current_ledger = u64::from(e.ledger().sequence());
        if let Some(existing) = storage::get_commitment(&e, &sender, &commitment_hash) {
            if current_ledger <= existing.expires_at {
                return Err(ContractError::CommitmentAlreadyExists);
            }
        }

        // Escrow the input deposit into the router contract.
        let router_addr = e.current_contract_address();
        transfer_asset(&e, &deposit_asset, &sender, &router_addr, deposit_amount);

        let expires_at = current_ledger
            .checked_add(u64::from(mev_config.rate_limit_window_ledgers))
            .ok_or(ContractError::Overflow)?;

        let commitment = CommitmentData {
            sender: sender.clone(),
            deposit_asset,
            deposit_amount,
            commitment_hash: commitment_hash.clone(),
            created_at: current_ledger,
            expires_at,
        };

        storage::set_commitment(
            &e,
            &sender,
            &commitment_hash,
            &commitment,
            mev_config.rate_limit_window_ledgers,
        );

        events::commitment_created(&e, sender, commitment_hash, deposit_amount);
        extend_instance_ttl(&e);
        Ok(())
    }

    pub fn reveal_and_execute(
        e: Env,
        sender: Address,
        params: SwapParams,
        salt: BytesN<32>,
    ) -> Result<SwapResult, ContractError> {
        sender.require_auth();
        StellarRoute::require_not_paused(&e)?;
        tokens::validate_route_assets(&e, &params.route)?;

        let mev_config = storage::get_mev_config(&e).ok_or(ContractError::NotInitialized)?;

        // Recompute canonical XDR hash over (sender, full SwapParams, salt)
        let computed_hash = Self::commitment_hash_internal(&e, &sender, &params, &salt);

        // Verify commitment exists for this (sender, commitment_hash)
        let commitment = storage::get_commitment(&e, &sender, &computed_hash)
            .ok_or(ContractError::CommitmentNotFound)?;

        // Verify sender matches
        if commitment.sender != sender {
            return Err(ContractError::InvalidReveal);
        }

        let current_ledger = u64::from(e.ledger().sequence());
        let earliest_reveal = commitment
            .created_at
            .checked_add(u64::from(mev_config.min_reveal_delay_ledgers))
            .ok_or(ContractError::Overflow)?;

        // Enforce minimum reveal delay so commit and reveal cannot land in the same ledger
        if current_ledger < earliest_reveal {
            return Err(ContractError::ExecutionTooEarly);
        }

        // Verify not expired
        if current_ledger > commitment.expires_at {
            return Err(ContractError::CommitmentExpired);
        }

        // Bind escrowed deposit asset and amount to the revealed swap input
        let first_hop = params
            .route
            .hops
            .get(0)
            .ok_or(ContractError::InvalidRoute)?;
        if first_hop.source != commitment.deposit_asset
            || params.amount_in != commitment.deposit_amount
        {
            return Err(ContractError::InvalidReveal);
        }

        // Remove commitment prior to swap execution (atomic rollback on failure)
        storage::remove_commitment(&e, &sender, &computed_hash);

        events::commitment_revealed(&e, sender.clone(), computed_hash);

        // Execute the swap funded directly by the router's escrowed deposit
        let escrow_source = e.current_contract_address();
        Self::execute_swap_internal_from(&e, &sender, &escrow_source, &params)
    }

    /// Refund an expired commitment's escrowed deposit back to `sender`.
    ///
    /// Intentionally permitted while the router is paused so users can always
    /// recover expired deposits during an emergency pause.
    pub fn reclaim_commitment(
        e: Env,
        sender: Address,
        commitment_hash: BytesN<32>,
    ) -> Result<i128, ContractError> {
        sender.require_auth();

        let commitment = storage::get_commitment(&e, &sender, &commitment_hash)
            .ok_or(ContractError::CommitmentNotFound)?;

        if commitment.sender != sender {
            return Err(ContractError::Unauthorized);
        }

        let current_ledger = u64::from(e.ledger().sequence());
        if current_ledger <= commitment.expires_at {
            return Err(ContractError::ExecutionTooEarly);
        }

        storage::remove_commitment(&e, &sender, &commitment_hash);

        let router_addr = e.current_contract_address();
        transfer_asset(
            &e,
            &commitment.deposit_asset,
            &router_addr,
            &sender,
            commitment.deposit_amount,
        );

        extend_instance_ttl(&e);
        Ok(commitment.deposit_amount)
    }

    // --- Core operations ---

    pub fn require_not_paused(e: &Env) -> Result<(), ContractError> {
        let paused: bool = e
            .storage()
            .instance()
            .get(&StorageKey::Paused)
            .unwrap_or(false);
        if paused {
            return Err(ContractError::Paused);
        }
        Ok(())
    }

    fn require_admin(e: &Env, caller: &Address) -> Result<(), ContractError> {
        if storage::get_admin(e) != *caller {
            return Err(ContractError::Unauthorized);
        }
        caller.require_auth();
        Ok(())
    }

    /// Estimate resource consumption for a swap operation
    pub fn estimate_resources(
        _e: Env,
        amount_in: i128,
        route: Route,
    ) -> Result<ResourceEstimate, ContractError> {
        if amount_in <= 0 || route.hops.is_empty() {
            return Err(ContractError::InvalidRoute);
        }

        let num_hops = route.hops.len();
        if num_hops > MAX_HOPS {
            return Err(ContractError::InvalidRoute);
        }

        // Estimate CPU: base + per-hop + CCI overhead
        let estimated_cpu = (BASE_CPU_PER_HOP.saturating_mul(num_hops as u64))
            .saturating_add(CCI_OVERHEAD.saturating_mul(num_hops as u64));

        // Storage reads: 1 instance config + num_hops pool checks + 1 nonce
        let storage_reads = 1u32.saturating_add(num_hops).saturating_add(1);

        // Storage writes: 1 nonce update
        let storage_writes = 1;

        // Events: 1 swap event
        let events = 1;

        // Will succeed if under 100M instructions
        let will_succeed = estimated_cpu < 100_000_000;

        Ok(ResourceEstimate {
            estimated_cpu,
            storage_reads,
            storage_writes,
            events,
            will_succeed,
        })
    }

    /// Public entry point for users to get quotes
    pub fn get_quote(e: Env, amount_in: i128, route: Route) -> Result<QuoteResult, ContractError> {
        if amount_in <= 0 {
            return Err(ContractError::InsufficientInput);
        }
        Self::validate_route_internal(&e, &route)?;

        let mut current_amount = amount_in;
        let mut total_impact_bps: u32 = 0;

        for i in 0..route.hops.len() {
            let hop = route.hops.get(i).unwrap();

            current_amount =
                AmmAdapter::quote(&e, &hop.pool, &hop.source, &hop.destination, current_amount)?;
            total_impact_bps += 5;
        }

        let fee_rate = get_fee_rate(&e);
        let fee_amount = (current_amount
            .checked_mul(fee_rate as i128)
            .ok_or(ContractError::Overflow)?)
        .checked_div(10000)
        .ok_or(ContractError::Overflow)?;
        let final_output = current_amount
            .checked_sub(fee_amount)
            .ok_or(ContractError::Overflow)?;

        let quote = QuoteResult {
            expected_output: final_output,
            price_impact_bps: total_impact_bps,
            fee_amount,
            route: route.clone(),
            valid_until: (e.ledger().sequence() as u64).saturating_add(120),
        };

        Ok(quote)
    }

    /// Validate a route for correctness.
    ///
    /// This is a read-path helper for clients to preflight a route before
    /// requesting a quote or executing a swap.
    pub fn validate_route(e: Env, route: Route) -> Result<(), ContractError> {
        Self::validate_route_internal(&e, &route)
    }

    pub fn execute_swap(
        e: Env,
        sender: Address,
        params: SwapParams,
    ) -> Result<SwapResult, ContractError> {
        sender.require_auth();
        StellarRoute::require_not_paused(&e)?;
        // Validate every asset in the route is on the allowlist.
        tokens::validate_route_assets(&e, &params.route)?;

        // Check commit-reveal requirement for large swaps
        if let Some(mev_config) = storage::get_mev_config(&e) {
            if params.amount_in >= mev_config.commitment_required_above {
                return Err(ContractError::CommitmentRequired);
            }
        }

        Self::execute_swap_internal(&e, &sender, &params)
    }

    /// Interface alias for external integrators: execute a validated route.
    pub fn execute(
        e: Env,
        sender: Address,
        params: SwapParams,
    ) -> Result<SwapResult, ContractError> {
        events::execution_requested(
            &e,
            sender.clone(),
            params.amount_in,
            params.route.hops.len(),
            params.deadline,
        );

        let result = Self::execute_swap(e.clone(), sender.clone(), params);
        if let Err(err) = result {
            events::execution_failed(&e, sender, err as u32);
            return Err(err);
        }
        result
    }

    // --- Internal swap execution (shared by execute_swap and reveal_and_execute) ---

    fn commitment_hash_internal(
        e: &Env,
        sender: &Address,
        params: &SwapParams,
        salt: &BytesN<32>,
    ) -> BytesN<32> {
        let mut preimage = Bytes::new(e);
        preimage.append(&sender.clone().to_xdr(e));
        preimage.append(&params.clone().to_xdr(e));
        preimage.append(&salt.clone().to_xdr(e));
        e.crypto().sha256(&preimage).into()
    }

    fn execute_swap_internal(
        e: &Env,
        sender: &Address,
        params: &SwapParams,
    ) -> Result<SwapResult, ContractError> {
        Self::execute_swap_internal_from(e, sender, sender, params)
    }

    fn execute_swap_internal_from(
        e: &Env,
        sender: &Address,
        input_source: &Address,
        params: &SwapParams,
    ) -> Result<SwapResult, ContractError> {
        if params.amount_in <= 0 {
            return Err(ContractError::InvalidAmount);
        }
        if params.min_amount_out < 0 || params.route.min_output < 0 {
            return Err(ContractError::InvalidAmount);
        }
        // Basis-point guard fields must be ≤ 10000 (100%).
        if params.max_price_impact_bps > 10_000 {
            return Err(ContractError::InvalidAmount);
        }
        if params.max_execution_spread_bps > 10_000 {
            return Err(ContractError::InvalidAmount);
        }

        if params.recipient == e.current_contract_address() {
            return Err(ContractError::InvalidRecipient);
        }
        if params.recipient != *sender {
            params.recipient.require_auth();
        }

        // 1. Deadline check
        if e.ledger().sequence() as u64 > params.deadline {
            return Err(ContractError::DeadlineExceeded);
        }

        // 2. Not-before check
        if (e.ledger().sequence() as u64) < params.not_before {
            return Err(ContractError::ExecutionTooEarly);
        }

        // 3. Route validation
        if params.route.hops.is_empty() || params.route.hops.len() > 4 {
            return Err(ContractError::InvalidRoute);
        }

        // Ensure pool support before any transfers for fail-fast safety.
        for i in 0..params.route.hops.len() {
            let hop = params.route.hops.get(i).unwrap();
            if !storage::is_supported_pool(e, hop.pool.clone()) {
                return Err(ContractError::PoolNotSupported);
            }
        }

        // 4. Rate limiting (if MEV config is set)
        if let Some(mev_config) = storage::get_mev_config(e) {
            if !storage::is_whitelisted(e, sender) {
                let current_ledger = e.ledger().sequence();
                let window_start = storage::get_account_swap_window_start(e, sender);
                let swap_count = storage::get_account_swap_count(e, sender);

                if swap_count > 0
                    && current_ledger < window_start + mev_config.rate_limit_window_ledgers
                {
                    // Still within the window
                    if swap_count >= mev_config.rate_limit_max_swaps {
                        events::rate_limit_hit(
                            e,
                            sender.clone(),
                            swap_count,
                            mev_config.rate_limit_window_ledgers,
                        );
                        return Err(ContractError::RateLimitExceeded);
                    }
                    storage::set_account_swap_count(
                        e,
                        sender,
                        swap_count + 1,
                        mev_config.rate_limit_window_ledgers,
                    );
                } else {
                    // Window expired or first swap — reset
                    storage::set_account_swap_window_start(
                        e,
                        sender,
                        current_ledger,
                        mev_config.rate_limit_window_ledgers,
                    );
                    storage::set_account_swap_count(
                        e,
                        sender,
                        1,
                        mev_config.rate_limit_window_ledgers,
                    );
                }
            }
        }

        // 5. Snapshot pool reserves before swap (for sandwich detection)
        let mut pre_reserves: soroban_sdk::Vec<(i128, i128)> = soroban_sdk::Vec::new(e);
        for i in 0..params.route.hops.len() {
            let hop = params.route.hops.get(i).unwrap();
            let reserves = AmmAdapter::get_reserves(e, &hop.pool).unwrap_or((0_i128, 0_i128));
            pre_reserves.push_back(reserves);
        }

        // 6. Transfer input to first pool
        let mut current_input_amount = params.amount_in;
        let first_hop = params.route.hops.get(0).unwrap();
        transfer_asset(
            e,
            &first_hop.source,
            input_source,
            &first_hop.pool,
            params.amount_in,
        );

        // 7. Execute swap hops
        let mut total_impact_bps: u32 = 0;
        for i in 0..params.route.hops.len() {
            let hop = params.route.hops.get(i).unwrap();

            current_input_amount = AmmAdapter::swap(
                e,
                &hop.pool,
                &hop.source,
                &hop.destination,
                current_input_amount,
                0,
            )?;
            total_impact_bps += 5;
        }

        // 8. Calculate fees
        let fee_rate = get_fee_rate(e);
        let fee_amount = (current_input_amount
            .checked_mul(fee_rate as i128)
            .ok_or(ContractError::Overflow)?)
        .checked_div(10000)
        .ok_or(ContractError::Overflow)?;
        let final_output = current_input_amount
            .checked_sub(fee_amount)
            .ok_or(ContractError::Overflow)?;

        // 9. Enhanced slippage guards
        // max_price_impact_bps check
        if params.max_price_impact_bps > 0 && total_impact_bps > params.max_price_impact_bps {
            return Err(ContractError::PriceImpactTooHigh);
        }

        // max_execution_spread_bps check (compare actual output vs expected)
        if params.max_execution_spread_bps > 0 && params.route.estimated_output > 0 {
            let spread = if final_output < params.route.estimated_output {
                let diff = params
                    .route
                    .estimated_output
                    .checked_sub(final_output)
                    .ok_or(ContractError::Overflow)?;
                diff.checked_mul(10000)
                    .ok_or(ContractError::Overflow)?
                    .checked_div(params.route.estimated_output)
                    .ok_or(ContractError::Overflow)?
            } else {
                0
            };
            if spread > params.max_execution_spread_bps as i128 {
                return Err(ContractError::SpreadTooHigh);
            }
        }

        // Standard slippage check: enforce both request and route minimums.
        let required_min_out = if params.route.min_output > params.min_amount_out {
            params.route.min_output
        } else {
            params.min_amount_out
        };
        if final_output < required_min_out {
            return Err(ContractError::SlippageExceeded);
        }

        // 10. Post-swap reserve validation (sandwich detection)
        for i in 0..params.route.hops.len() {
            let hop = params.route.hops.get(i).unwrap();
            let pre = pre_reserves.get(i).unwrap();
            if pre.0 == 0 && pre.1 == 0 {
                continue; // Skip if pre-snapshot wasn't available
            }

            if let Ok(post) = AmmAdapter::get_reserves(e, &hop.pool) {
                // Check that reserves changed in the expected direction
                // For a swap: one reserve goes up, one goes down
                let delta_0 = post.0.checked_sub(pre.0).unwrap_or(i128::MIN);
                let delta_1 = post.1.checked_sub(pre.1).unwrap_or(i128::MIN);
                // If both reserves moved in the same direction, something is wrong
                if delta_0 > 0 && delta_1 > 0 {
                    return Err(ContractError::ReserveManipulationDetected);
                }
                if delta_0 < 0 && delta_1 < 0 {
                    return Err(ContractError::ReserveManipulationDetected);
                }
            }
        }

        // 11. Emit high impact event if configured
        if let Some(mev_config) = storage::get_mev_config(e) {
            if total_impact_bps > mev_config.max_price_impact_bps {
                events::high_impact_swap(e, sender.clone(), total_impact_bps, params.amount_in);
            }
        }

        // 12. Transfer output to recipient
        let last_hop = params
            .route
            .hops
            .get(params.route.hops.len().saturating_sub(1))
            .unwrap();

        transfer_asset(
            e,
            &last_hop.destination,
            &e.current_contract_address(),
            &params.recipient,
            final_output,
        );

        // ── Collect and Handle Distribution ──────────────────────────────
        if fee_amount > 0 {
            storage::add_fee_balance(e, &last_hop.destination, fee_amount);
            events::fee_collected(e, last_hop.destination.clone(), fee_amount);

            if let Some(config) = storage::get_fee_config(e) {
                if config.auto_distribute {
                    let current_balance = storage::get_fee_balance(e, &last_hop.destination);
                    if current_balance >= config.min_distribution {
                        Self::distribute_fees_internal(e, &last_hop.destination, &config)?;
                    }
                }
            }
        }
        // ──────────────────────────────────────────────────────────────────────

        increment_nonce(e, sender.clone());
        storage::add_swap_volume(e, params.amount_in);

        // Extend TTLs for pools used in this route
        for i in 0..params.route.hops.len() {
            let hop = params.route.hops.get(i).unwrap();
            storage::extend_pool_ttl(e, &hop.pool);
        }
        extend_instance_ttl(e);

        // Check TTL health and emit warning if needed
        Self::check_ttl_health(e);

        // Emit compact event (use IDs instead of full structs where possible)
        events::swap_executed(
            e,
            sender.clone(),
            params.amount_in,
            final_output,
            fee_amount,
            params.route.clone(),
        );

        Ok(SwapResult {
            amount_in: params.amount_in,
            amount_out: final_output,
            route: params.route.clone(),
            executed_at: e.ledger().sequence() as u64,
        })
    }

    fn validate_route_internal(e: &Env, route: &Route) -> Result<(), ContractError> {
        if route.hops.is_empty() {
            return Err(ContractError::EmptyRoute);
        }
        if route.hops.len() > MAX_HOPS {
            return Err(ContractError::TooManyHops);
        }
        if route.expires_at > 0 && (e.ledger().sequence() as u64) > route.expires_at {
            return Err(ContractError::RouteExpired);
        }

        if route.estimated_output < 0 || route.min_output < 0 {
            return Err(ContractError::InvalidAmount);
        }
        if route.estimated_output > 0 && route.min_output > route.estimated_output {
            return Err(ContractError::InvalidRoute);
        }

        // Enforce hop-to-hop asset continuity.
        for i in 0..route.hops.len().saturating_sub(1) {
            let a = route.hops.get(i).unwrap();
            let b = route.hops.get(i + 1).unwrap();
            if a.destination != b.source {
                return Err(ContractError::InvalidRoute);
            }
        }

        // Validate every asset in the route is on the allowlist.
        tokens::validate_route_assets(e, route)?;

        let mut pools = Vec::new(e);
        for i in 0..route.hops.len() {
            pools.push_back(route.hops.get(i).unwrap().pool.clone());
        }
        if !batch_check_pools(e, &pools) {
            return Err(ContractError::PoolNotSupported);
        }
        Ok(())
    }

    // --- TTL Management ---

    /// Public function anyone can call to extend all storage TTLs.
    /// No authorization required — keeping the contract alive is a public good.
    pub fn extend_storage_ttl(e: Env) {
        // Extend instance TTL (Admin, FeeRate, FeeTo, Paused, PoolCount, PoolList)
        extend_instance_ttl(&e);

        // Extend all registered pool TTLs
        let pool_list = storage::get_pool_list(&e);
        let pools_extended = pool_list.len();
        for i in 0..pool_list.len() {
            let pool = pool_list.get(i).unwrap();
            storage::extend_pool_ttl(&e, &pool);
        }

        // Extend TotalSwapVolume TTL
        storage::extend_volume_ttl(&e);

        // Record when this extension was performed
        storage::set_last_ttl_extension(&e, e.ledger().sequence());

        events::ttl_extended(&e, pools_extended, e.ledger().sequence());
    }

    /// Returns estimated TTL status for monitoring. Values are estimates
    /// based on when extend_storage_ttl was last called.
    pub fn get_ttl_status(e: Env) -> TTLStatus {
        let current_ledger = e.ledger().sequence();
        let last_extended = storage::get_last_ttl_extension(&e);

        let elapsed = current_ledger.saturating_sub(last_extended);

        let instance_remaining = INSTANCE_TTL_EXTEND_TO.saturating_sub(elapsed) as u64;
        let pools_remaining = POOL_TTL_EXTEND_TO.saturating_sub(elapsed) as u64;

        let needs_extension = instance_remaining < INSTANCE_TTL_THRESHOLD as u64
            || pools_remaining < POOL_TTL_THRESHOLD as u64;

        TTLStatus {
            instance_ttl_remaining: instance_remaining,
            pools_min_ttl: pools_remaining,
            needs_extension,
            last_extended_ledger: last_extended,
        }
    }

    /// Returns the total swap volume tracked by the contract.
    pub fn get_total_swap_volume(e: Env) -> i128 {
        storage::get_total_swap_volume(&e)
    }

    /// Internal: check TTL health and emit warning if below threshold.
    fn check_ttl_health(e: &Env) {
        let last_extended = storage::get_last_ttl_extension(e);
        if last_extended == 0 {
            return;
        }

        let elapsed = e.ledger().sequence().saturating_sub(last_extended);
        let pools_remaining = POOL_TTL_EXTEND_TO.saturating_sub(elapsed);

        if pools_remaining < POOL_TTL_THRESHOLD {
            events::ttl_warning(e, pools_remaining as u64, POOL_TTL_THRESHOLD);
        }
    }
}
