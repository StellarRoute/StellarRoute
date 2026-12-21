//! Multi-signature governance for the StellarRoute router contract.
//!
//! Critical operations (fee changes, pool registration, pause, upgrade, signer
//! management) require M-of-N approvals from an authorized signer set. A single
//! compromised key cannot execute any privileged action unilaterally.
//!
//! Flow:
//!   1. Any signer calls `propose()` → receives a proposal ID.
//!      The proposer's signature counts as the first approval.
//!   2. Other signers call `approve(proposal_id)`.
//!      When the threshold is reached the action auto-executes.
//!   3. Alternatively, anyone can call `execute(proposal_id)` once the
//!      threshold is met (useful when the last approver is a hardware wallet
//!      that cannot trigger a follow-up tx in the same call).
//!   4. The original proposer (or a majority of signers) can `cancel()`.
//!
//! Guardian:
//!   A single trusted address (e.g. a hot key in a multi-sig cold-wallet
//!   setup) that may call `guardian_pause()`. Unpausing still requires a
//!   full multi-sig proposal.

use crate::errors::ContractError;
use crate::storage::{self, extend_instance_ttl};
use crate::types::{GovernanceConfig, Proposal, ProposalAction};
use crate::{events, storage::StorageKey};
use soroban_sdk::{Address, Env, Vec};

// Maximum number of authorized signers.
const MAX_SIGNERS: u32 = 10;

// ─── Internal helpers ─────────────────────────────────────────────────────────

/// Returns `true` if `addr` is in the governance signer list.
fn is_signer(config: &GovernanceConfig, addr: &Address) -> bool {
    for i in 0..config.signers.len() {
        if config.signers.get(i).unwrap() == *addr {
            return true;
        }
    }
    false
}

/// Returns `true` if `addr` has already approved proposal `p`.
fn has_approved(p: &Proposal, addr: &Address) -> bool {
    for i in 0..p.approvals.len() {
        if p.approvals.get(i).unwrap() == *addr {
            return true;
        }
    }
    false
}

/// Count approvals on `p` whose address is still in the current signer set.
///
/// Approvals from signers removed after the proposal was created must not
/// count toward the threshold at execute time.
fn count_valid_approvals(config: &GovernanceConfig, p: &Proposal) -> u32 {
    let mut count: u32 = 0;
    for i in 0..p.approvals.len() {
        let approver = p.approvals.get(i).unwrap();
        if is_signer(config, &approver) {
            count += 1;
        }
    }
    count
}

/// Execute the privileged action encoded in a proposal.
fn dispatch_action(e: &Env, action: ProposalAction) -> Result<(), ContractError> {
    match action {
        ProposalAction::SetFeeRate(rate) => {
            if rate > 1000 {
                return Err(ContractError::InvalidAmount);
            }
            storage::set_fee_rate(e, rate);
        }
        ProposalAction::SetFeeTo(addr) => {
            e.storage().instance().set(&StorageKey::FeeTo, &addr);
        }
        ProposalAction::SetFeeConfig(config) => {
            // Validate max 5 recipients
            if config.recipients.len() > 5 {
                return Err(ContractError::InvalidFeeConfig);
            }

            // Validate shares sum to exactly 10000 bps (100%)
            let mut total_bps: u32 = 0;
            for recipient in config.recipients.iter() {
                total_bps = total_bps
                    .checked_add(recipient.share_bps)
                    .ok_or(ContractError::InvalidFeeConfig)?;
            }
            if total_bps != 10000 {
                return Err(ContractError::InvalidFeeConfig);
            }

            storage::set_fee_config(e, &config);
        }
        ProposalAction::RegisterPool(pool, _pool_type) => {
            let key = StorageKey::SupportedPool(pool.clone());
            e.storage().persistent().set(&key, &true);
            e.storage().persistent().extend_ttl(&key, 17280, 17280 * 30);
            let new_count = storage::get_pool_count(e)
                .checked_add(1)
                .unwrap_or_else(|| panic!("pool count overflow"));
            storage::set_pool_count(e, new_count);
            events::pool_registered(e, pool);
        }
        ProposalAction::DeregisterPool(pool) => {
            let key = StorageKey::SupportedPool(pool);
            e.storage().persistent().remove(&key);
            let count = storage::get_pool_count(e);
            if count > 0 {
                storage::set_pool_count(e, count.saturating_sub(1));
            }
        }
        ProposalAction::Pause => {
            e.storage().instance().set(&StorageKey::Paused, &true);
            events::paused(e);
        }
        ProposalAction::Unpause => {
            e.storage().instance().set(&StorageKey::Paused, &false);
            events::unpaused(e);
        }
        ProposalAction::Upgrade(wasm_hash) => {
            // Delegate to the upgrade module.
            crate::upgrade::execute_wasm_upgrade(e, wasm_hash)?;
        }
        ProposalAction::AddSigner(new_signer) => {
            let mut config = storage::get_governance(e);
            if config.signers.len() >= MAX_SIGNERS {
                return Err(ContractError::SignerLimitReached);
            }
            config.signers.push_back(new_signer);
            storage::set_governance(e, &config);
        }
        ProposalAction::RemoveSigner(signer) => {
            let mut config = storage::get_governance(e);
            // Prevent dropping below threshold.
            if config.signers.len() <= config.threshold {
                return Err(ContractError::ThresholdNotMet);
            }
            let mut updated = Vec::new(e);
            for i in 0..config.signers.len() {
                let s = config.signers.get(i).unwrap();
                if s != signer {
                    updated.push_back(s);
                }
            }
            config.signers = updated;
            storage::set_governance(e, &config);
        }
        ProposalAction::ChangeThreshold(new_threshold) => {
            let mut config = storage::get_governance(e);
            if new_threshold == 0 || new_threshold > config.signers.len() {
                return Err(ContractError::InvalidAmount);
            }
            config.threshold = new_threshold;
            storage::set_governance(e, &config);
        }
    }
    Ok(())
}

// ─── Public API ───────────────────────────────────────────────────────────────

/// Initialize the multi-sig governance system.
///
/// Called from `router::initialize()`. Records the governance config and sets
/// the optional guardian address.
pub fn init_governance(
    e: &Env,
    signers: Vec<Address>,
    threshold: u32,
    proposal_ttl: u64,
    guardian: Option<Address>,
) -> Result<(), ContractError> {
    if signers.is_empty() || threshold == 0 || threshold > signers.len() {
        return Err(ContractError::InvalidAmount);
    }
    if signers.len() > MAX_SIGNERS {
        return Err(ContractError::SignerLimitReached);
    }
    // A zero TTL makes every proposal immediately expired on creation.
    if proposal_ttl == 0 {
        return Err(ContractError::InvalidAmount);
    }
    // Reject duplicate signers.
    for i in 0..signers.len() {
        for j in (i + 1)..signers.len() {
            if signers.get(i).unwrap() == signers.get(j).unwrap() {
                return Err(ContractError::InvalidAmount);
            }
        }
    }
    // Reject the contract itself as a signer.
    let contract = e.current_contract_address();
    for i in 0..signers.len() {
        if signers.get(i).unwrap() == contract {
            return Err(ContractError::InvalidRecipient);
        }
    }

    let config = GovernanceConfig {
        signers,
        threshold,
        proposal_ttl,
    };
    storage::set_governance(e, &config);

    if let Some(g) = guardian {
        storage::set_guardian(e, &g);
        events::guardian_set(e, g);
    }

    Ok(())
}

/// Migrate from single-admin to multi-sig governance. One-way and irreversible.
pub fn migrate_to_multisig(
    e: &Env,
    admin: Address,
    signers: Vec<Address>,
    threshold: u32,
    proposal_ttl: u64,
    guardian: Option<Address>,
) -> Result<(), ContractError> {
    // Only callable by the current single admin.
    admin.require_auth();
    let current_admin = storage::get_admin(e);
    if current_admin != admin {
        return Err(ContractError::Unauthorized);
    }
    if storage::is_multisig(e) {
        return Err(ContractError::AlreadyInitialized);
    }
    init_governance(e, signers, threshold, proposal_ttl, guardian)
}

/// Create a new governance proposal. The proposer's signature counts as the
/// first approval.
pub fn propose(
    e: &Env,
    proposer: Address,
    action: ProposalAction,
) -> Result<u64, ContractError> {
    proposer.require_auth();
    let config = storage::get_governance(e);
    if !is_signer(&config, &proposer) {
        return Err(ContractError::Unauthorized);
    }

    let id = storage::get_next_proposal_id(e);
    storage::set_next_proposal_id(e, id + 1);

    let mut approvals = Vec::new(e);
    approvals.push_back(proposer.clone());

    let now = e.ledger().timestamp();
    let expires_at = now.saturating_add(config.proposal_ttl);

    let proposal = Proposal {
        id,
        proposer: proposer.clone(),
        action,
        approvals,
        created_at: now,
        expires_at,
        executed: false,
        cancelled: false,
    };
    storage::set_proposal(e, &proposal);
    extend_instance_ttl(e);

    events::proposal_created(e, id, proposer);
    Ok(id)
}

/// Approve a pending proposal. Auto-executes when the threshold is reached.
pub fn approve(e: &Env, signer: Address, proposal_id: u64) -> Result<(), ContractError> {
    signer.require_auth();
    let config = storage::get_governance(e);
    if !is_signer(&config, &signer) {
        return Err(ContractError::Unauthorized);
    }

    let mut proposal = storage::get_proposal(e, proposal_id)?;
    if proposal.executed {
        return Err(ContractError::AlreadyExecuted);
    }
    if proposal.cancelled {
        return Err(ContractError::ProposalCancelled);
    }
    if e.ledger().timestamp() > proposal.expires_at {
        return Err(ContractError::ProposalExpired);
    }
    if has_approved(&proposal, &signer) {
        return Err(ContractError::AlreadyApproved);
    }

    proposal.approvals.push_back(signer.clone());
    storage::set_proposal(e, &proposal);
    events::proposal_approved(e, proposal_id, signer);

    // Recount against the current signer set before auto-executing.
    if count_valid_approvals(&config, &proposal) >= config.threshold {
        execute_proposal(e, proposal_id)?;
    }

    Ok(())
}

/// Execute a proposal once the threshold of current signers has approved it.
pub fn execute_proposal(e: &Env, proposal_id: u64) -> Result<(), ContractError> {
    let config = storage::get_governance(e);
    let mut proposal = storage::get_proposal(e, proposal_id)?;
    if proposal.executed {
        return Err(ContractError::AlreadyExecuted);
    }
    if proposal.cancelled {
        return Err(ContractError::ProposalCancelled);
    }
    if e.ledger().timestamp() > proposal.expires_at {
        return Err(ContractError::ProposalExpired);
    }

    // Only approvals from addresses still in the current signer set count.
    if count_valid_approvals(&config, &proposal) < config.threshold {
        return Err(ContractError::ThresholdNotMet);
    }

    proposal.executed = true;
    storage::set_proposal(e, &proposal);
    dispatch_action(e, proposal.action.clone())?;
    events::proposal_executed(e, proposal_id);
    Ok(())
}

/// Cancel a pending proposal. Callable by the original proposer or a majority
/// of the current signer set.
pub fn cancel_proposal(e: &Env, caller: Address, proposal_id: u64) -> Result<(), ContractError> {
    caller.require_auth();
    let config = storage::get_governance(e);
    let mut proposal = storage::get_proposal(e, proposal_id)?;
    if proposal.executed {
        return Err(ContractError::AlreadyExecuted);
    }
    if proposal.cancelled {
        return Err(ContractError::ProposalCancelled);
    }

    let is_proposer = proposal.proposer == caller;
    let is_majority = is_signer(&config, &caller)
        && count_valid_approvals(&config, &proposal) * 2 > config.signers.len();
    if !is_proposer && !is_majority {
        return Err(ContractError::Unauthorized);
    }

    proposal.cancelled = true;
    storage::set_proposal(e, &proposal);
    events::proposal_cancelled(e, proposal_id);
    Ok(())
}

/// Guardian pause: a single trusted address may pause the contract.
pub fn guardian_pause(e: &Env, guardian: Address) -> Result<(), ContractError> {
    guardian.require_auth();
    let stored = storage::get_guardian(e);
    if stored != guardian {
        return Err(ContractError::Unauthorized);
    }
    e.storage().instance().set(&StorageKey::Paused, &true);
    events::paused(e);
    Ok(())
}
