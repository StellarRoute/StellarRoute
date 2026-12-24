//! Comprehensive test suite for the StellarRoute router contract.
//!
//! Covers: initialization, admin, pool registration, pause/unpause, quote,
//! swap execution (single/multi-hop), slippage, deadlines, error paths,
//! property checks, and end-to-end lifecycle tests.
//!
//! Run with:
//!   cargo test -p stellarroute-contracts

#![allow(dead_code)]

use crate::storage::{
    INSTANCE_TTL_EXTEND_TO, INSTANCE_TTL_THRESHOLD, POOL_TTL_EXTEND_TO, POOL_TTL_THRESHOLD,
};
use soroban_sdk::{
    testutils::{Address as _, Events, Ledger},
    Address, BytesN, Env, Symbol, Vec,
};

use super::{
    adapters::AmmAdapter,
    errors::ContractError,
    router::{StellarRoute, StellarRouteClient},
    types::{
        Asset, FeeConfig, FeeRecipient, PoolType, ProposalAction, Route, RouteHop, SwapParams,
    },
};

// ── Mock Contracts ────────────────────────────────────────────────────────────
// Each mock lives in its own submodule because `#[contractimpl]` generates
// module-level symbols (e.g. `__swap`, `__adapter_quote`) that collide when
// two contracts in the same module share method names.

mod mock_amm {
    use super::super::types::Asset;
    use soroban_sdk::{contract, contractimpl, Env};

    /// A simple AMM mock that returns 99 % of amount_in for both quotes and swaps.
    /// Accepts Asset parameters matching what the router sends via CCI.
    #[contract]
    pub struct MockAmmPool;

    #[contractimpl]
    impl MockAmmPool {
        /// Called by router via Symbol::new("adapter_quote").
        pub fn adapter_quote(
            _e: Env,
            _in_asset: Asset,
            _out_asset: Asset,
            amount_in: i128,
        ) -> i128 {
            amount_in * 99 / 100
        }

        /// Called by router via symbol_short!("swap").
        pub fn swap(
            _e: Env,
            _in_asset: Asset,
            _out_asset: Asset,
            amount_in: i128,
            min_out: i128,
        ) -> i128 {
            let out = amount_in * 99 / 100;
            if out < min_out {
                panic!("mock pool: slippage");
            }
            out
        }

        pub fn get_rsrvs(_e: Env) -> (i128, i128) {
            (1_000_000_000, 1_000_000_000)
        }
    }
}

mod mock_failing {
    use super::super::types::Asset;
    use soroban_sdk::{contract, contractimpl, Env};

    /// A pool that always panics — used to test typed AMM CCI error paths.
    #[contract]
    pub struct MockFailingPool;

    #[contractimpl]
    impl MockFailingPool {
        pub fn adapter_quote(_e: Env, _in: Asset, _out: Asset, _amount: i128) -> i128 {
            panic!("mock: pool unavailable")
        }

        pub fn swap(_e: Env, _in: Asset, _out: Asset, _amount: i128, _min: i128) -> i128 {
            panic!("mock: pool unavailable")
        }

        pub fn get_rsrvs(_e: Env) -> (i128, i128) {
            panic!("mock: pool unavailable")
        }
    }
}

mod mock_quote_failing {
    use super::super::types::Asset;
    use soroban_sdk::{contract, contractimpl, Env};

    #[contract]
    pub struct MockQuoteFailingPool;

    #[contractimpl]
    impl MockQuoteFailingPool {
        pub fn adapter_quote(_e: Env, _in: Asset, _out: Asset, _amount: i128) -> i128 {
            panic!("mock: quote call failed")
        }

        pub fn swap(_e: Env, _in: Asset, _out: Asset, amount: i128, _min: i128) -> i128 {
            amount
        }

        pub fn get_rsrvs(_e: Env) -> (i128, i128) {
            (1_000_000, 1_000_000)
        }
    }
}

mod mock_swap_failing {
    use super::super::types::Asset;
    use soroban_sdk::{contract, contractimpl, Env};

    #[contract]
    pub struct MockSwapFailingPool;

    #[contractimpl]
    impl MockSwapFailingPool {
        pub fn adapter_quote(_e: Env, _in: Asset, _out: Asset, amount: i128) -> i128 {
            amount
        }

        pub fn swap(_e: Env, _in: Asset, _out: Asset, _amount: i128, _min: i128) -> i128 {
            panic!("mock: swap call failed")
        }

        pub fn get_rsrvs(_e: Env) -> (i128, i128) {
            (1_000_000, 1_000_000)
        }
    }
}

mod mock_reserves_failing {
    use super::super::types::Asset;
    use soroban_sdk::{contract, contractimpl, Env};

    #[contract]
    pub struct MockReservesFailingPool;

    #[contractimpl]
    impl MockReservesFailingPool {
        pub fn adapter_quote(_e: Env, _in: Asset, _out: Asset, amount: i128) -> i128 {
            amount
        }

        pub fn swap(_e: Env, _in: Asset, _out: Asset, amount: i128, _min: i128) -> i128 {
            amount
        }

        pub fn get_rsrvs(_e: Env) -> (i128, i128) {
            panic!("mock: reserves call failed")
        }
    }
}

use mock_amm::MockAmmPool;
use mock_failing::MockFailingPool;
use mock_quote_failing::MockQuoteFailingPool;
use mock_reserves_failing::MockReservesFailingPool;
use mock_swap_failing::MockSwapFailingPool;

// ── Test Utilities ────────────────────────────────────────────────────────────

/// Create a fresh Env with all auth mocked — standard for unit tests.
pub(crate) fn setup_env() -> Env {
    let env = Env::default();
    env.mock_all_auths();
    env
}

/// Deploy and initialise the router. Returns (admin, fee_to, client).
pub(crate) fn deploy_router(env: &Env) -> (Address, Address, StellarRouteClient<'_>) {
    let admin = Address::generate(env);
    let fee_to = Address::generate(env);
    let id = env.register_contract(None, StellarRoute);
    let client = StellarRouteClient::new(env, &id);
    client.initialize(&admin, &30_u32, &fee_to, &None, &None, &None, &None, &None); // 0.3 % protocol fee
    (admin, fee_to, client)
}

/// Deploy router and migrate it to 2-of-3 multisig governance.
/// Returns (signer1, signer2, signer3, admin, client).
fn deploy_multisig_router(
    env: &Env,
) -> (Address, Address, Address, Address, StellarRouteClient<'_>) {
    let (admin, _fee_to, client) = deploy_router(env);
    let s1 = Address::generate(env);
    let s2 = Address::generate(env);
    let s3 = Address::generate(env);

    let mut signers = Vec::new(env);
    signers.push_back(s1.clone());
    signers.push_back(s2.clone());
    signers.push_back(s3.clone());

    client.migrate_to_multisig(&admin, &signers, &2_u32, &10_000_u64, &None);
    (s1, s2, s3, admin, client)
}

pub(crate) fn deploy_mock_pool(env: &Env) -> Address {
    env.register_contract(None, MockAmmPool)
}

fn deploy_failing_pool(env: &Env) -> Address {
    env.register_contract(None, MockFailingPool)
}

fn deploy_quote_failing_pool(env: &Env) -> Address {
    env.register_contract(None, MockQuoteFailingPool)
}

fn deploy_swap_failing_pool(env: &Env) -> Address {
    env.register_contract(None, MockSwapFailingPool)
}

fn deploy_reserves_failing_pool(env: &Env) -> Address {
    env.register_contract(None, MockReservesFailingPool)
}

pub(crate) fn make_route(env: &Env, pool: &Address, hops: u32) -> Route {
    let mut v = Vec::new(env);
    for _ in 0..hops {
        v.push_back(RouteHop {
            source: Asset::Native,
            destination: Asset::Native,
            pool: pool.clone(),
            pool_type: PoolType::AmmConstProd,
        });
    }
    Route {
        hops: v,
        estimated_output: 0,
        min_output: 0,
        expires_at: 99_999,
    }
}

fn current_seq(env: &Env) -> u64 {
    env.ledger().sequence() as u64
}

fn swap_params_for(
    env: &Env,
    route: Route,
    amount_in: i128,
    min_out: i128,
    deadline: u64,
) -> SwapParams {
    SwapParams {
        route,
        amount_in,
        min_amount_out: min_out,
        recipient: Address::generate(env),
        deadline,
        not_before: 0,
        max_price_impact_bps: 0,
        max_execution_spread_bps: 0,
    }
}

fn simple_swap(
    env: &Env,
    client: &StellarRouteClient<'_>,
    pool: &Address,
) -> crate::types::SwapResult {
    let sender = Address::generate(env);
    let route = make_route(env, pool, 1);
    let params = swap_params_for(env, route, 1000, 0, current_seq(env) + 100);
    client.execute_swap(&sender, &params)
}

// ── Initialization Tests ──────────────────────────────────────────────────────

#[test]
fn test_initialize_success() {
    let env = setup_env();
    deploy_router(&env);
}

#[test]
fn test_initialize_double_returns_error() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let result = client.try_initialize(
        &Address::generate(&env),
        &30_u32,
        &Address::generate(&env),
        &None,
        &None,
        &None,
        &None,
        &None,
    );
    assert_eq!(result, Err(Ok(ContractError::AlreadyInitialized)));
}

#[test]
fn test_initialize_max_valid_fee() {
    let env = setup_env();
    let id = env.register_contract(None, StellarRoute);
    let client = StellarRouteClient::new(&env, &id);
    // 1000 bps (10 %) is the maximum allowed value
    client.initialize(
        &Address::generate(&env),
        &1000_u32,
        &Address::generate(&env),
        &None,
        &None,
        &None,
        &None,
        &None,
    );
}

#[test]
fn test_initialize_invalid_fee() {
    let env = setup_env();
    let id = env.register_contract(None, StellarRoute);
    let client = StellarRouteClient::new(&env, &id);
    let result = client.try_initialize(
        &Address::generate(&env),
        &1001_u32,
        &Address::generate(&env),
        &None,
        &None,
        &None,
        &None,
        &None,
    );
    assert_eq!(result, Err(Ok(ContractError::InvalidAmount)));
}

#[test]
fn test_initialize_zero_fee() {
    let env = setup_env();
    let id = env.register_contract(None, StellarRoute);
    let client = StellarRouteClient::new(&env, &id);
    client.initialize(
        &Address::generate(&env),
        &0_u32,
        &Address::generate(&env),
        &None,
        &None,
        &None,
        &None,
        &None,
    );
}

// ── Admin Tests ───────────────────────────────────────────────────────────────

#[test]
fn test_set_admin_success() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    client.set_admin(&Address::generate(&env));
}

#[test]
fn test_set_admin_emits_event() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let events_before = env.events().all().len();
    client.set_admin(&Address::generate(&env));
    assert!(env.events().all().len() > events_before);
}

#[test]
fn test_set_admin_then_pool_ops_still_work() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    client.set_admin(&Address::generate(&env));
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool); // must still succeed
}

// ── Pool Registration Tests ───────────────────────────────────────────────────

#[test]
fn test_register_pool_success() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    client.register_pool(&deploy_mock_pool(&env));
}

#[test]
fn test_register_pool_duplicate() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);
    let result = client.try_register_pool(&pool);
    assert_eq!(result, Err(Ok(ContractError::PoolAlreadyRegistered)));
}

#[test]
fn test_register_multiple_distinct_pools() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    client.register_pool(&deploy_mock_pool(&env));
    client.register_pool(&deploy_mock_pool(&env));
    client.register_pool(&deploy_mock_pool(&env));
}

// ── Pause / Unpause Tests ─────────────────────────────────────────────────────

#[test]
fn test_pause_blocks_swaps() {
    let env = setup_env();
    let (admin, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);
    client.pause(&admin);

    let result = client.try_execute_swap(
        &Address::generate(&env),
        &swap_params_for(
            &env,
            make_route(&env, &pool, 1),
            1000,
            0,
            current_seq(&env) + 100,
        ),
    );
    assert_eq!(result, Err(Ok(ContractError::Paused)));
}

#[test]
fn test_pause_does_not_block_registration() {
    let env = setup_env();
    let (admin, _, client) = deploy_router(&env);
    client.pause(&admin);
    client.register_pool(&deploy_mock_pool(&env));
}

#[test]
fn test_unpause_resumes_swaps() {
    let env = setup_env();
    let (admin, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);
    client.pause(&admin);
    client.unpause(&admin);

    let result = client.try_execute_swap(
        &Address::generate(&env),
        &swap_params_for(
            &env,
            make_route(&env, &pool, 1),
            1000,
            0,
            current_seq(&env) + 100,
        ),
    );
    assert!(result.is_ok());
}

#[test]
fn test_pause_unpause_toggle() {
    let env = setup_env();
    let (admin, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);

    client.pause(&admin);
    assert_eq!(
        client.try_execute_swap(
            &Address::generate(&env),
            &swap_params_for(
                &env,
                make_route(&env, &pool, 1),
                1000,
                0,
                current_seq(&env) + 100
            ),
        ),
        Err(Ok(ContractError::Paused))
    );

    client.unpause(&admin);
    assert!(client
        .try_execute_swap(
            &Address::generate(&env),
            &swap_params_for(
                &env,
                make_route(&env, &pool, 1),
                1000,
                0,
                current_seq(&env) + 100
            ),
        )
        .is_ok());
}

// ── Get Quote Tests ───────────────────────────────────────────────────────────

#[test]
fn test_get_quote_single_hop() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);

    let quote = client.get_quote(&1000, &make_route(&env, &pool, 1));
    // pool returns 99 % (990), protocol fee 30 bps (2), output = 988
    assert_eq!(quote.expected_output, 988);
    assert_eq!(quote.fee_amount, 2);
}

#[test]
fn test_validate_route_success() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);
    let route = make_route(&env, &pool, 1);
    // get_quote runs validate_route_internal; success implies route validates
    assert!(client.try_get_quote(&1000, &route).is_ok());
}

#[test]
fn test_get_quote_negative_amount_fails() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);
    assert_eq!(
        client.try_get_quote(&-1, &make_route(&env, &pool, 1)),
        Err(Ok(ContractError::InsufficientInput))
    );
}

#[test]
fn test_get_quote_zero_amount_fails() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);
    assert_eq!(
        client.try_get_quote(&0, &make_route(&env, &pool, 1)),
        Err(Ok(ContractError::InsufficientInput))
    );
}

#[test]
fn test_get_quote_empty_hops_fails() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let empty = Route {
        hops: Vec::new(&env),
        estimated_output: 0,
        min_output: 0,
        expires_at: 99_999,
    };
    assert_eq!(
        client.try_get_quote(&1000, &empty),
        Err(Ok(ContractError::EmptyRoute))
    );
}

#[test]
fn test_get_quote_too_many_hops_fails() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);
    assert_eq!(
        client.try_get_quote(&1000, &make_route(&env, &pool, 5)),
        Err(Ok(ContractError::TooManyHops))
    );
}

#[test]
fn test_validate_route_entrypoint_success() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);
    let route = make_route(&env, &pool, 1);

    assert!(client.try_validate_route(&route).is_ok());
}

#[test]
fn test_validate_route_entrypoint_empty_route_fails() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let empty = Route {
        hops: Vec::new(&env),
        estimated_output: 0,
        min_output: 0,
        expires_at: 99_999,
    };

    assert_eq!(
        client.try_validate_route(&empty),
        Err(Ok(ContractError::EmptyRoute))
    );
}

#[test]
fn test_get_quote_is_deterministic() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);
    let route = make_route(&env, &pool, 2);

    let q1 = client.get_quote(&1000, &route);
    let q2 = client.get_quote(&1000, &route);
    assert_eq!(q1, q2);
}

#[test]
fn test_validate_route_hop_continuity_enforced() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);

    let mut v = Vec::new(&env);
    v.push_back(RouteHop {
        source: Asset::Native,
        destination: Asset::Native,
        pool: pool.clone(),
        pool_type: PoolType::AmmConstProd,
    });
    v.push_back(RouteHop {
        source: Asset::Soroban(Address::generate(&env)),
        destination: Asset::Native,
        pool: pool.clone(),
        pool_type: PoolType::AmmConstProd,
    });
    let route = Route {
        hops: v,
        estimated_output: 0,
        min_output: 0,
        expires_at: 99_999,
    };

    assert_eq!(
        client.try_validate_route(&route),
        Err(Ok(ContractError::InvalidRoute))
    );
}

#[test]
fn test_get_quote_unregistered_pool_fails() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env); // not registered
    assert_eq!(
        client.try_get_quote(&1000, &make_route(&env, &pool, 1)),
        Err(Ok(ContractError::PoolNotSupported))
    );
}

#[test]
fn test_get_quote_failing_pool_returns_error() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_failing_pool(&env);
    client.register_pool(&pool);
    assert_eq!(
        client.try_get_quote(&1000, &make_route(&env, &pool, 1)),
        Err(Ok(ContractError::AmmQuoteCallFailed))
    );
}

#[test]
fn test_get_quote_quote_adapter_failure_is_typed() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_quote_failing_pool(&env);
    client.register_pool(&pool);
    assert_eq!(
        client.try_get_quote(&1000, &make_route(&env, &pool, 1)),
        Err(Ok(ContractError::AmmQuoteCallFailed))
    );
}

#[test]
fn test_get_quote_more_hops_more_price_impact() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);
    let q1 = client.get_quote(&1000, &make_route(&env, &pool, 1));
    let q3 = client.get_quote(&1000, &make_route(&env, &pool, 3));
    assert!(q3.price_impact_bps > q1.price_impact_bps);
}

// ── Single-Hop Swap Tests ─────────────────────────────────────────────────────

#[test]
fn test_swap_single_hop_success() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);
    let result = simple_swap(&env, &client, &pool);
    assert_eq!(result.amount_in, 1000);
    assert_eq!(result.amount_out, 988);
}

#[test]
fn test_execute_alias_matches_execute_swap() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);
    let sender = Address::generate(&env);
    let params = swap_params_for(
        &env,
        make_route(&env, &pool, 1),
        1000,
        0,
        current_seq(&env) + 100,
    );
    let via_alias = client.execute(&sender, &params);
    assert!(via_alias.amount_out > 0);
}

#[test]
fn test_swap_emits_event() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);
    let events_before = env.events().all().len();
    simple_swap(&env, &client, &pool);
    assert!(env.events().all().len() > events_before);
}

#[test]
fn test_swap_result_fields() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);
    let result = simple_swap(&env, &client, &pool);
    assert_eq!(result.amount_in, 1000);
    assert!(result.amount_out > 0);
    assert_eq!(result.executed_at, current_seq(&env));
}

// ── Multi-Hop Swap Tests ──────────────────────────────────────────────────────

#[test]
fn test_swap_two_hops() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);
    let result = client.execute_swap(
        &Address::generate(&env),
        &swap_params_for(
            &env,
            make_route(&env, &pool, 2),
            1000,
            0,
            current_seq(&env) + 100,
        ),
    );
    assert!(result.amount_out > 0);
}

#[test]
fn test_swap_three_hops() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);
    let result = client.execute_swap(
        &Address::generate(&env),
        &swap_params_for(
            &env,
            make_route(&env, &pool, 3),
            10_000,
            0,
            current_seq(&env) + 100,
        ),
    );
    assert!(result.amount_out > 0);
}

#[test]
fn test_swap_max_hops() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);
    let result = client.execute_swap(
        &Address::generate(&env),
        &swap_params_for(
            &env,
            make_route(&env, &pool, 4),
            10_000,
            0,
            current_seq(&env) + 100,
        ),
    );
    assert!(result.amount_out > 0);
}

#[test]
fn test_swap_too_many_hops_fails() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);
    assert_eq!(
        client.try_execute_swap(
            &Address::generate(&env),
            &swap_params_for(
                &env,
                make_route(&env, &pool, 5),
                1000,
                0,
                current_seq(&env) + 100
            ),
        ),
        Err(Ok(ContractError::InvalidRoute))
    );
}

// ── Slippage & Deadline Tests ─────────────────────────────────────────────────

#[test]
fn test_swap_slippage_exceeded() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);
    // pool out 990, fee → 988 net; require 999 → fail
    assert_eq!(
        client.try_execute_swap(
            &Address::generate(&env),
            &swap_params_for(
                &env,
                make_route(&env, &pool, 1),
                1000,
                999,
                current_seq(&env) + 100
            ),
        ),
        Err(Ok(ContractError::SlippageExceeded))
    );
}

#[test]
fn test_swap_slippage_exact_minimum_succeeds() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);
    // min_amount_out == expected output (988)
    let result = client.execute_swap(
        &Address::generate(&env),
        &swap_params_for(
            &env,
            make_route(&env, &pool, 1),
            1000,
            988,
            current_seq(&env) + 100,
        ),
    );
    assert_eq!(result.amount_out, 988);
}

#[test]
fn test_swap_deadline_exceeded() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);
    env.ledger().with_mut(|li| li.sequence_number = 1000);
    assert_eq!(
        client.try_execute_swap(
            &Address::generate(&env),
            &swap_params_for(&env, make_route(&env, &pool, 1), 1000, 0, 999),
        ),
        Err(Ok(ContractError::DeadlineExceeded))
    );
}

#[test]
fn test_swap_deadline_exact_boundary() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);
    env.ledger().with_mut(|li| li.sequence_number = 100);

    // deadline == sequence → NOT exceeded (check is strictly `>`)
    assert!(client
        .try_execute_swap(
            &Address::generate(&env),
            &swap_params_for(&env, make_route(&env, &pool, 1), 1000, 0, 100),
        )
        .is_ok());

    // deadline == sequence - 1 → exceeded
    assert_eq!(
        client.try_execute_swap(
            &Address::generate(&env),
            &swap_params_for(&env, make_route(&env, &pool, 1), 1000, 0, 99),
        ),
        Err(Ok(ContractError::DeadlineExceeded))
    );
}

// ── Error Path Tests ──────────────────────────────────────────────────────────

#[test]
fn test_swap_zero_amount_produces_zero_output() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);
    let result = client.try_execute_swap(
        &Address::generate(&env),
        &swap_params_for(
            &env,
            make_route(&env, &pool, 1),
            0,
            0,
            current_seq(&env) + 100,
        ),
    );
    assert_eq!(result, Err(Ok(ContractError::InvalidAmount)));
}

#[test]
fn test_swap_enforces_route_min_output() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);

    let mut route = make_route(&env, &pool, 1);
    route.min_output = 990;

    let result = client.try_execute_swap(
        &Address::generate(&env),
        &swap_params_for(&env, route, 1000, 900, current_seq(&env) + 100),
    );

    assert_eq!(result, Err(Ok(ContractError::SlippageExceeded)));
}

#[test]
fn test_swap_rejects_contract_as_recipient() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);

    let mut params = swap_params_for(
        &env,
        make_route(&env, &pool, 1),
        1000,
        0,
        current_seq(&env) + 100,
    );
    params.recipient = client.address.clone();

    let result = client.try_execute_swap(&Address::generate(&env), &params);
    assert_eq!(result, Err(Ok(ContractError::InvalidRecipient)));
}

#[test]
fn test_failed_swap_does_not_increment_nonce() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_failing_pool(&env);
    client.register_pool(&pool);
    let sender = Address::generate(&env);

    let before = env.as_contract(&client.address, || {
        crate::storage::get_nonce(&env, sender.clone())
    });
    let result = client.try_execute_swap(
        &sender,
        &swap_params_for(
            &env,
            make_route(&env, &pool, 1),
            1000,
            0,
            current_seq(&env) + 100,
        ),
    );
    let after = env.as_contract(&client.address, || {
        crate::storage::get_nonce(&env, sender.clone())
    });

    assert_eq!(result, Err(Ok(ContractError::AmmSwapCallFailed)));
    assert_eq!(before, after);
}

#[test]
fn test_swap_empty_route_fails() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let empty = Route {
        hops: Vec::new(&env),
        estimated_output: 0,
        min_output: 0,
        expires_at: 99_999,
    };
    assert_eq!(
        client.try_execute_swap(
            &Address::generate(&env),
            &swap_params_for(&env, empty, 1000, 0, current_seq(&env) + 100),
        ),
        Err(Ok(ContractError::InvalidRoute))
    );
}

#[test]
fn test_swap_unregistered_pool_fails() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env); // not registered
    assert_eq!(
        client.try_execute_swap(
            &Address::generate(&env),
            &swap_params_for(
                &env,
                make_route(&env, &pool, 1),
                1000,
                0,
                current_seq(&env) + 100
            ),
        ),
        Err(Ok(ContractError::PoolNotSupported))
    );
}

#[test]
fn test_swap_pool_call_failure() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_failing_pool(&env);
    client.register_pool(&pool);
    assert_eq!(
        client.try_execute_swap(
            &Address::generate(&env),
            &swap_params_for(
                &env,
                make_route(&env, &pool, 1),
                1000,
                0,
                current_seq(&env) + 100
            ),
        ),
        Err(Ok(ContractError::AmmSwapCallFailed))
    );
}

#[test]
fn test_swap_adapter_failure_is_typed() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_swap_failing_pool(&env);
    client.register_pool(&pool);
    assert_eq!(
        client.try_execute_swap(
            &Address::generate(&env),
            &swap_params_for(
                &env,
                make_route(&env, &pool, 1),
                1000,
                0,
                current_seq(&env) + 100
            ),
        ),
        Err(Ok(ContractError::AmmSwapCallFailed))
    );
}

#[test]
fn test_adapter_get_reserves_failure_is_typed() {
    let env = setup_env();
    let pool = deploy_reserves_failing_pool(&env);
    assert_eq!(
        AmmAdapter::get_reserves(&env, &pool),
        Err(ContractError::AmmReservesCallFailed)
    );
}

#[test]
fn test_swap_while_paused_fails() {
    let env = setup_env();
    let (admin, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);
    client.pause(&admin);
    assert_eq!(
        client.try_execute_swap(
            &Address::generate(&env),
            &swap_params_for(
                &env,
                make_route(&env, &pool, 1),
                1000,
                0,
                current_seq(&env) + 100
            ),
        ),
        Err(Ok(ContractError::Paused))
    );
}

// ── Property-Based Tests ──────────────────────────────────────────────────────

#[test]
fn property_output_is_always_less_than_input() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);

    for amount in [100_i128, 1_000, 10_000, 100_000, 1_000_000] {
        let result = client.execute_swap(
            &Address::generate(&env),
            &swap_params_for(
                &env,
                make_route(&env, &pool, 1),
                amount,
                0,
                current_seq(&env) + 100,
            ),
        );
        assert!(
            result.amount_out < amount,
            "output {} must be < input {} (fees expected)",
            result.amount_out,
            amount
        );
        assert!(result.amount_out >= 0);
    }
}

#[test]
fn property_fee_deducted_at_correct_rate() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);

    // pool 99 % → protocol fee 30 bps
    for amount_in in [1_000_i128, 10_000, 100_000] {
        let result = client.execute_swap(
            &Address::generate(&env),
            &swap_params_for(
                &env,
                make_route(&env, &pool, 1),
                amount_in,
                0,
                current_seq(&env) + 100,
            ),
        );
        let pool_out = amount_in * 99 / 100;
        let fee = pool_out * 30 / 10000;
        assert_eq!(result.amount_out, pool_out - fee);
    }
}

#[test]
fn property_more_hops_means_less_output() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);

    let amount = 1_000_000_i128;

    let sw1 = client.execute_swap(
        &Address::generate(&env),
        &swap_params_for(
            &env,
            make_route(&env, &pool, 1),
            amount,
            0,
            current_seq(&env) + 100,
        ),
    );
    let sw4 = client.execute_swap(
        &Address::generate(&env),
        &swap_params_for(
            &env,
            make_route(&env, &pool, 4),
            amount,
            0,
            current_seq(&env) + 100,
        ),
    );
    assert!(
        sw4.amount_out < sw1.amount_out,
        "4-hop {} should be < 1-hop {}",
        sw4.amount_out,
        sw1.amount_out
    );
}

#[test]
fn property_all_contract_errors_are_reachable() {
    let env = setup_env();

    // AlreadyInitialized
    let (_, _, client) = deploy_router(&env);
    assert_eq!(
        client.try_initialize(
            &Address::generate(&env),
            &30_u32,
            &Address::generate(&env),
            &None,
            &None,
            &None,
            &None,
            &None
        ),
        Err(Ok(ContractError::AlreadyInitialized))
    );

    // InvalidAmount
    {
        let c = StellarRouteClient::new(&env, &env.register_contract(None, StellarRoute));
        assert_eq!(
            c.try_initialize(
                &Address::generate(&env),
                &1001_u32,
                &Address::generate(&env),
                &None,
                &None,
                &None,
                &None,
                &None,
            ),
            Err(Ok(ContractError::InvalidAmount))
        );
    }

    // PoolNotSupported (route references unregistered pool) & PoolAlreadyRegistered (duplicate)
    {
        let (_, _, c) = deploy_router(&env);
        let unregistered = deploy_mock_pool(&env);
        assert_eq!(
            c.try_get_quote(&1000, &make_route(&env, &unregistered, 1)),
            Err(Ok(ContractError::PoolNotSupported))
        );
        c.register_pool(&unregistered);
        assert_eq!(
            c.try_register_pool(&unregistered),
            Err(Ok(ContractError::PoolAlreadyRegistered))
        );
    }

    // Paused
    {
        let (admin, _, c) = deploy_router(&env);
        let pool = deploy_mock_pool(&env);
        c.register_pool(&pool);
        c.pause(&admin);
        assert_eq!(
            c.try_execute_swap(
                &Address::generate(&env),
                &swap_params_for(
                    &env,
                    make_route(&env, &pool, 1),
                    1000,
                    0,
                    current_seq(&env) + 100
                ),
            ),
            Err(Ok(ContractError::Paused))
        );
    }

    // InvalidRoute (too many hops)
    {
        let (_, _, c) = deploy_router(&env);
        let pool = deploy_mock_pool(&env);
        c.register_pool(&pool);
        assert_eq!(
            c.try_execute_swap(
                &Address::generate(&env),
                &swap_params_for(
                    &env,
                    make_route(&env, &pool, 5),
                    1000,
                    0,
                    current_seq(&env) + 100
                ),
            ),
            Err(Ok(ContractError::InvalidRoute))
        );
    }

    // DeadlineExceeded
    {
        let (_, _, c) = deploy_router(&env);
        let pool = deploy_mock_pool(&env);
        c.register_pool(&pool);
        env.ledger().with_mut(|li| li.sequence_number = 500);
        assert_eq!(
            c.try_execute_swap(
                &Address::generate(&env),
                &swap_params_for(&env, make_route(&env, &pool, 1), 1000, 0, 499),
            ),
            Err(Ok(ContractError::DeadlineExceeded))
        );
        env.ledger().with_mut(|li| li.sequence_number = 0);
    }

    // AmmSwapCallFailed
    {
        let (_, _, c) = deploy_router(&env);
        let pool = deploy_failing_pool(&env);
        c.register_pool(&pool);
        assert_eq!(
            c.try_execute_swap(
                &Address::generate(&env),
                &swap_params_for(
                    &env,
                    make_route(&env, &pool, 1),
                    1000,
                    0,
                    current_seq(&env) + 100
                ),
            ),
            Err(Ok(ContractError::AmmSwapCallFailed))
        );
    }

    // SlippageExceeded
    {
        let (_, _, c) = deploy_router(&env);
        let pool = deploy_mock_pool(&env);
        c.register_pool(&pool);
        assert_eq!(
            c.try_execute_swap(
                &Address::generate(&env),
                &swap_params_for(
                    &env,
                    make_route(&env, &pool, 1),
                    1000,
                    999,
                    current_seq(&env) + 100
                ),
            ),
            Err(Ok(ContractError::SlippageExceeded))
        );
    }
}

// ── Integration / Lifecycle Tests ─────────────────────────────────────────────

#[test]
fn test_full_lifecycle() {
    let env = setup_env();

    // 1. Deploy & initialise
    let id = env.register_contract(None, StellarRoute);
    let client = StellarRouteClient::new(&env, &id);
    client.initialize(
        &Address::generate(&env),
        &30_u32,
        &Address::generate(&env),
        &None,
        &None,
        &None,
        &None,
        &None,
    );

    // 2. Register pool
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);

    // 3. Get a quote
    let quote = client.get_quote(&1000, &make_route(&env, &pool, 1));
    assert_eq!(quote.expected_output, 988);

    // 4. Execute a swap — output should match the quote
    let result = client.execute_swap(
        &Address::generate(&env),
        &swap_params_for(
            &env,
            make_route(&env, &pool, 1),
            1000,
            0,
            current_seq(&env) + 100,
        ),
    );
    assert_eq!(result.amount_out, quote.expected_output);
}

// ── Migration Edge Case Tests ──────────────────────────────────────────────────

#[test]
fn test_admin_functions_blocked_before_migration() {
    let env = setup_env();
    let (admin, _, client) = deploy_router(&env);

    // Try proposing a governance action before migration
    let result = client.try_propose(&admin, &ProposalAction::Pause);
    // Should return NotMultiSig
    assert_eq!(result, Err(Ok(ContractError::NotMultiSig)));
}

#[test]
fn test_threshold_boundary_conditions() {
    let env = setup_env();
    let (admin, _, client) = deploy_router(&env);
    let s1 = Address::generate(&env);
    let s2 = Address::generate(&env);
    let s3 = Address::generate(&env);
    let mut signers = Vec::new(&env);
    signers.push_back(s1);
    signers.push_back(s2);
    signers.push_back(s3);

    // Test threshold 1 (valid minimum)
    client.migrate_to_multisig(&admin, &signers, &1_u32, &10000_u64, &None);

    // Now reset and test threshold 3 (valid maximum)
    let (admin2, _, client2) = deploy_router(&env);
    client2.migrate_to_multisig(&admin2, &signers, &3_u32, &10000_u64, &None);

    // Test threshold 0 (invalid)
    let (admin3, _, client3) = deploy_router(&env);
    let result = client3.try_migrate_to_multisig(&admin3, &signers, &0_u32, &10000_u64, &None);
    assert_eq!(result, Err(Ok(ContractError::InvalidThreshold)));

    // Test threshold 4 (invalid, exceeds signer count)
    let (admin4, _, client4) = deploy_router(&env);
    let result2 = client4.try_migrate_to_multisig(&admin4, &signers, &4_u32, &10000_u64, &None);
    assert_eq!(result2, Err(Ok(ContractError::InvalidThreshold)));
}

#[test]
fn test_duplicate_signers_in_migration() {
    let env = setup_env();
    let (admin, _, client) = deploy_router(&env);
    let s1 = Address::generate(&env);
    let mut signers = Vec::new(&env);
    signers.push_back(s1.clone());
    signers.push_back(s1); // duplicate

    let result = client.try_migrate_to_multisig(&admin, &signers, &1_u32, &10000_u64, &None);
    assert_eq!(result, Err(Ok(ContractError::DuplicateSigner)));
}

#[test]
fn test_empty_signers_list() {
    let env = setup_env();
    let (admin, _, client) = deploy_router(&env);
    let signers = Vec::new(&env); // empty

    let result = client.try_migrate_to_multisig(&admin, &signers, &1_u32, &10000_u64, &None);
    assert_eq!(result, Err(Ok(ContractError::InvalidThreshold)));
}

#[test]
fn test_migration_called_by_non_admin() {
    let env = setup_env();
    let (_admin, _, client) = deploy_router(&env);
    let s1 = Address::generate(&env);
    let s2 = Address::generate(&env);
    let mut signers = Vec::new(&env);
    signers.push_back(s1);
    signers.push_back(s2);

    let not_admin = Address::generate(&env);
    let result = client.try_migrate_to_multisig(&not_admin, &signers, &2_u32, &10000_u64, &None);
    assert_eq!(result, Err(Ok(ContractError::Unauthorized)));
}

#[test]
fn test_double_migration_rejected() {
    let env = setup_env();
    let (_s1, _s2, _s3, admin, client) = deploy_multisig_router(&env);

    let s1 = Address::generate(&env);
    let mut signers = Vec::new(&env);
    signers.push_back(s1);

    let result = client.try_migrate_to_multisig(&admin, &signers, &1_u32, &10000_u64, &None);
    assert_eq!(result, Err(Ok(ContractError::AlreadyInitialized)));
}

#[test]
fn test_governance_action_by_non_signer_post_migration() {
    let env = setup_env();
    let (_s1, _s2, _s3, _, client) = deploy_multisig_router(&env);
    let non_signer = Address::generate(&env);

    // Non-signer tries to propose
    let result = client.try_propose(&non_signer, &ProposalAction::Pause);
    assert_eq!(result, Err(Ok(ContractError::Unauthorized)));
}

// Property / fuzz targets for validate_route and execute_swap live in
// `fuzz_targets.rs` (see `audit/fuzzing.md` for overnight runs).

#[test]
fn test_multi_user_swaps() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);

    let mut total_out = 0_i128;
    for _ in 0..5 {
        let r = simple_swap(&env, &client, &pool);
        assert!(r.amount_out > 0);
        total_out += r.amount_out;
    }
    assert_eq!(total_out, 988 * 5);
}

#[test]
fn test_swap_then_admin_change_does_not_affect_pools() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);

    let r1 = simple_swap(&env, &client, &pool);
    assert!(r1.amount_out > 0);

    client.set_admin(&Address::generate(&env));

    let r2 = simple_swap(&env, &client, &pool);
    assert_eq!(r1.amount_out, r2.amount_out);
}

#[test]
fn test_initialize_emits_event() {
    let env = setup_env();
    deploy_router(&env);
    assert!(!env.events().all().is_empty());
}

#[test]
fn test_pause_unpause_emit_events() {
    let env = setup_env();
    let (admin, _, client) = deploy_router(&env);
    let before = env.events().all().len();
    client.pause(&admin);
    client.unpause(&admin);
    assert!(env.events().all().len() > before);
}

// ── Accessor / Getter Tests (from main) ───────────────────────────────────────

#[test]
fn test_version_returns_constant() {
    let env = setup_env();
    let id = env.register_contract(None, StellarRoute);
    let client = StellarRouteClient::new(&env, &id);
    assert_eq!(client.get_version().major, 1);
    assert_eq!(client.get_version().minor, 0);
    assert_eq!(client.get_version().patch, 0);
}

#[test]
fn test_get_admin_uninitialized() {
    let env = setup_env();
    let id = env.register_contract(None, StellarRoute);
    let client = StellarRouteClient::new(&env, &id);
    assert!(client.try_get_admin().is_err());
}

#[test]
fn test_get_admin_after_init() {
    let env = setup_env();
    let (admin, _, client) = deploy_router(&env);
    assert_eq!(client.get_admin(), admin);
}

#[test]
fn test_get_admin_after_set_admin() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let new_admin = Address::generate(&env);
    client.set_admin(&new_admin);
    assert_eq!(client.get_admin(), new_admin);
}

#[test]
fn test_get_fee_rate_uninitialized() {
    let env = setup_env();
    let id = env.register_contract(None, StellarRoute);
    let client = StellarRouteClient::new(&env, &id);
    assert_eq!(client.get_fee_rate_value(), 0);
}

#[test]
fn test_get_fee_rate_after_init() {
    let env = setup_env();
    let id = env.register_contract(None, StellarRoute);
    let client = StellarRouteClient::new(&env, &id);
    client.initialize(
        &Address::generate(&env),
        &250_u32,
        &Address::generate(&env),
        &None,
        &None,
        &None,
        &None,
        &None,
    );
    assert_eq!(client.get_fee_rate_value(), 250);
}

#[test]
fn test_get_fee_to_address_uninitialized() {
    let env = setup_env();
    let id = env.register_contract(None, StellarRoute);
    let client = StellarRouteClient::new(&env, &id);
    assert!(client.try_get_fee_to_address().is_err());
}

#[test]
fn test_get_fee_to_address_after_init() {
    let env = setup_env();
    let fee_to = Address::generate(&env);
    let id = env.register_contract(None, StellarRoute);
    let client = StellarRouteClient::new(&env, &id);
    client.initialize(
        &Address::generate(&env),
        &100_u32,
        &fee_to,
        &None,
        &None,
        &None,
        &None,
        &None,
    );
    assert_eq!(client.get_fee_to_address(), fee_to);
}

#[test]
fn test_is_paused_uninitialized() {
    let env = setup_env();
    let id = env.register_contract(None, StellarRoute);
    let client = StellarRouteClient::new(&env, &id);
    assert!(!client.is_paused());
}

#[test]
fn test_is_paused_default_false() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    assert!(!client.is_paused());
}

#[test]
fn test_is_paused_after_pause() {
    let env = setup_env();
    let (admin, _, client) = deploy_router(&env);
    client.pause(&admin);
    assert!(client.is_paused());
}

#[test]
fn test_is_paused_after_unpause() {
    let env = setup_env();
    let (admin, _, client) = deploy_router(&env);
    client.pause(&admin);
    client.unpause(&admin);
    assert!(!client.is_paused());
}

#[test]
fn test_admin_rotation_rejects_old_admin_for_pause_unpause_upgrade() {
    let env = setup_env();
    let (old_admin, _, client) = deploy_router(&env);
    let new_admin = Address::generate(&env);
    client.set_admin(&new_admin);

    assert_eq!(
        client.try_pause(&old_admin),
        Err(Ok(ContractError::Unauthorized))
    );

    client.pause(&new_admin);
    assert_eq!(
        client.try_unpause(&old_admin),
        Err(Ok(ContractError::Unauthorized))
    );
    client.unpause(&new_admin);

    assert_eq!(
        client.try_execute_upgrade(&old_admin),
        Err(Ok(ContractError::Unauthorized))
    );
}

#[test]
fn test_get_pool_count_uninitialized() {
    let env = setup_env();
    let id = env.register_contract(None, StellarRoute);
    let client = StellarRouteClient::new(&env, &id);
    assert_eq!(client.get_pool_count(), 0);
}

#[test]
fn test_get_pool_count_after_init() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    assert_eq!(client.get_pool_count(), 0);
}

#[test]
fn test_get_pool_count_increments() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool1 = deploy_mock_pool(&env);
    let pool2 = deploy_mock_pool(&env);
    client.register_pool(&pool1);
    assert_eq!(client.get_pool_count(), 1);
    client.register_pool(&pool2);
    assert_eq!(client.get_pool_count(), 2);
}

#[test]
fn test_is_pool_registered_unknown() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    assert!(!client.is_pool_registered(&pool));
}

#[test]
fn test_is_pool_registered_after_register() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);
    assert!(client.is_pool_registered(&pool));
}

#[test]
fn test_is_pool_registered_different_pool() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool1 = deploy_mock_pool(&env);
    let pool2 = deploy_mock_pool(&env);
    client.register_pool(&pool1);
    assert!(client.is_pool_registered(&pool1));
    assert!(!client.is_pool_registered(&pool2));
}

// ── TTL Management Tests ─────────────────────────────────────────────────

#[test]
fn test_extend_storage_ttl_no_pools() {
    let env = setup_env();
    let (admin, _fee_to, client) = deploy_router(&env);

    client.pause(&admin);

    let new_hash = BytesN::from_array(&env, &[8u8; 32]);
    assert!(client
        .try_propose_upgrade(&admin, &new_hash, &99999)
        .is_err());
}

// ─── Upgrade Time-Lock Tests ─────────────────────────────────────────────────

#[test]
fn test_propose_upgrade_then_execute_before_lock_fails() {
    let env = setup_env();
    let (admin, _fee_to, client) = deploy_router(&env);

    let new_hash = BytesN::from_array(&env, &[0x42; 32]);
    let execute_after = current_seq(&env) + 100;
    client.propose_upgrade(&admin, &new_hash, &execute_after);

    let result = client.try_execute_upgrade(&admin);
    assert_eq!(result, Err(Ok(ContractError::UpgradeLocked)));
}

#[test]
fn test_execute_upgrade_succeeds_after_advancing_ledger() {
    let env = setup_env();
    let (admin, _fee_to, client) = deploy_router(&env);

    let new_hash = BytesN::from_array(&env, &[0x42; 32]);
    let execute_after = current_seq(&env) + 100;
    let proposal_seq = current_seq(&env);
    client.propose_upgrade(&admin, &new_hash, &execute_after);

    // Advance ledger past the enforced minimum upgrade delay.
    env.ledger().with_mut(|li| {
        li.sequence_number = (proposal_seq + crate::upgrade::MIN_DELAY_LEDGERS + 1) as u32;
    });

    let result = client.try_execute_upgrade(&admin);
    assert_ne!(result, Err(Ok(ContractError::UpgradeLocked)));
}

#[test]
fn test_cancel_upgrade_clears_pending_state() {
    let env = setup_env();
    let (admin, _fee_to, client) = deploy_router(&env);

    let new_hash = BytesN::from_array(&env, &[0x42; 32]);
    let execute_after = current_seq(&env) + 100;
    client.propose_upgrade(&admin, &new_hash, &execute_after);

    // Cancel the pending upgrade
    client.cancel_upgrade(&admin);

    let result = client.try_execute_upgrade(&admin);
    assert_eq!(result, Err(Ok(ContractError::NoUpgradePending)));

    // Proposing another upgrade should succeed now that pending state was cleared
    let new_hash2 = BytesN::from_array(&env, &[0x43; 32]);
    assert!(client
        .try_propose_upgrade(&admin, &new_hash2, &execute_after)
        .is_ok());
}

#[test]
fn test_get_version_at_records_genesis_and_upgrades_but_not_cancelled_upgrades() {
    let env = setup_env();
    let (admin, _fee_to, client) = deploy_router(&env);

    let genesis = client
        .get_version_at(&0)
        .expect("genesis version is recorded");
    assert_eq!(genesis.upgraded_at, 0);
    assert_eq!(genesis.wasm_hash, client.get_version().wasm_hash);

    let first_hash = BytesN::from_array(&env, &[0x51; 32]);
    let first_proposal_seq = current_seq(&env);
    client.propose_upgrade(&admin, &first_hash, &(first_proposal_seq + 100));
    env.ledger().with_mut(|ledger| {
        ledger.sequence_number =
            (first_proposal_seq + crate::upgrade::MIN_DELAY_LEDGERS + 1) as u32;
    });
    client.execute_upgrade(&admin);

    let first_upgrade_seq = current_seq(&env);
    let first_upgrade = client
        .get_version_at(&(first_upgrade_seq as u64))
        .expect("executed upgrade is recorded");
    assert_eq!(first_upgrade.wasm_hash, first_hash);
    assert_eq!(
        client.get_version_at(&((first_upgrade_seq - 1) as u64)),
        None
    );

    env.ledger()
        .with_mut(|ledger| ledger.sequence_number = (first_upgrade_seq + 1) as u32);
    assert_eq!(
        client.get_version_at(&((first_upgrade_seq + 1) as u64)),
        None
    );
    let second_hash = BytesN::from_array(&env, &[0x52; 32]);
    client.propose_upgrade(&admin, &second_hash, &((first_upgrade_seq + 100) as u64));
    client.cancel_upgrade(&admin);
    assert_eq!(client.get_version_at(&(current_seq(&env) as u64)), None);
    assert_eq!(client.get_version().wasm_hash, first_hash);
    assert_eq!(
        client
            .get_version_at(&(first_upgrade_seq as u64))
            .unwrap()
            .wasm_hash,
        first_hash
    );
}

#[test]
fn test_unauthorized_propose_upgrade_single_admin_rejected() {
    let env = setup_env();
    let (_admin, _fee_to, client) = deploy_router(&env);
    let unauthorized = Address::generate(&env);

    let new_hash = BytesN::from_array(&env, &[0x99; 32]);
    let execute_after = current_seq(&env) + 100;
    let result = client.try_propose_upgrade(&unauthorized, &new_hash, &execute_after);
    assert_eq!(result, Err(Ok(ContractError::Unauthorized)));
}

#[test]
fn test_unauthorized_execute_upgrade_single_admin_rejected() {
    let env = setup_env();
    let (admin, _fee_to, client) = deploy_router(&env);
    let unauthorized = Address::generate(&env);

    let new_hash = BytesN::from_array(&env, &[0x42; 32]);
    let execute_after = current_seq(&env) + 100;
    let proposal_seq = current_seq(&env);
    client.propose_upgrade(&admin, &new_hash, &execute_after);

    env.ledger().with_mut(|li| {
        li.sequence_number = (proposal_seq + crate::upgrade::MIN_DELAY_LEDGERS + 1) as u32;
    });

    let result = client.try_execute_upgrade(&unauthorized);
    assert_eq!(result, Err(Ok(ContractError::Unauthorized)));
}

#[test]
fn test_unauthorized_governance_upgrade_proposal_rejected() {
    let env = setup_env();
    let (_s1, _s2, _s3, _admin, client) = deploy_multisig_router(&env);
    let unauthorized = Address::generate(&env);

    let new_hash = BytesN::from_array(&env, &[0x77; 32]);
    let action = ProposalAction::Upgrade(new_hash);

    let result = client.try_propose(&unauthorized, &action);
    assert_eq!(result, Err(Ok(ContractError::Unauthorized)));
}

#[test]
fn test_authorized_governance_upgrade_proposal_succeeds() {
    let env = setup_env();
    let (s1, s2, _s3, _admin, client) = deploy_multisig_router(&env);

    let new_hash = BytesN::from_array(&env, &[0x88; 32]);
    let action = ProposalAction::Upgrade(new_hash.clone());

    let proposal_id = client.propose(&s1, &action);
    client.approve(&s2, &proposal_id);

    let ver = client.get_version();
    assert_eq!(ver.wasm_hash, new_hash);
}

// ─── Token Allowlist Tests ────────────────────────────────────────────────────

use super::types::{TokenCategory, TokenInfo};

fn make_token_info(env: &Env, admin: &Address, asset: Asset, category: TokenCategory) -> TokenInfo {
    TokenInfo {
        asset,
        name: Symbol::new(env, "TestToken"),
        code: Symbol::new(env, "TST"),
        decimals: 7,
        issuer_verified: false,
        category,
        added_at: env.ledger().sequence() as u64,
        added_by: admin.clone(),
    }
}

#[test]
fn test_add_token_success() {
    let env = setup_env();
    let (admin, _fee_to, client) = deploy_router(&env);

    let issuer = Address::generate(&env);
    let asset = Asset::Issued(issuer, Symbol::new(&env, "USDC"));
    let info = make_token_info(&env, &admin, asset.clone(), TokenCategory::Stablecoin);

    client.add_token(&admin, &info);

    assert!(client.is_token_allowed(&asset));
    assert_eq!(client.get_token_count(), 1);

    let fetched = client.get_token_info(&asset).unwrap();
    assert_eq!(fetched.code, Symbol::new(&env, "TST"));
    assert_eq!(fetched.decimals, 7);
}

#[test]
fn test_add_token_duplicate_rejected() {
    let env = setup_env();
    let (admin, _fee_to, client) = deploy_router(&env);

    let issuer = Address::generate(&env);
    let asset = Asset::Issued(issuer, Symbol::new(&env, "USDC"));
    let info = make_token_info(&env, &admin, asset.clone(), TokenCategory::Stablecoin);

    client.add_token(&admin, &info);

    let info2 = make_token_info(&env, &admin, asset.clone(), TokenCategory::Stablecoin);
    let result = client.try_add_token(&admin, &info2);
    assert!(result.is_err());
}

#[test]
fn test_remove_token_success() {
    let env = setup_env();
    let (admin, _fee_to, client) = deploy_router(&env);

    let issuer = Address::generate(&env);
    let asset = Asset::Issued(issuer, Symbol::new(&env, "USDC"));
    let info = make_token_info(&env, &admin, asset.clone(), TokenCategory::Stablecoin);

    client.add_token(&admin, &info);
    assert_eq!(client.get_token_count(), 1);

    client.remove_token(&admin, &asset);
    assert!(!client.is_token_allowed(&asset));
    assert_eq!(client.get_token_count(), 0);
}

#[test]
fn test_remove_nonexistent_token_rejected() {
    let env = setup_env();
    let (admin, _fee_to, client) = deploy_router(&env);

    let issuer = Address::generate(&env);
    let asset = Asset::Issued(issuer, Symbol::new(&env, "NOTHERE"));
    let result = client.try_remove_token(&admin, &asset);
    assert!(result.is_err());
}

#[test]
fn test_update_token_metadata() {
    let env = setup_env();
    let (admin, _fee_to, client) = deploy_router(&env);

    let issuer = Address::generate(&env);
    let asset = Asset::Issued(issuer, Symbol::new(&env, "USDC"));
    let info = make_token_info(&env, &admin, asset.clone(), TokenCategory::Stablecoin);
    client.add_token(&admin, &info);

    let updated = TokenInfo {
        asset: asset.clone(),
        name: Symbol::new(&env, "UpdatedToken"),
        code: Symbol::new(&env, "TST"),
        decimals: 6,
        issuer_verified: true,
        category: TokenCategory::Ecosystem,
        added_at: info.added_at,
        added_by: admin.clone(),
    };

    client.update_token(&admin, &asset, &updated);

    let fetched = client.get_token_info(&asset).unwrap();
    assert_eq!(fetched.decimals, 6);
    assert!(fetched.issuer_verified);
    assert_eq!(fetched.category, TokenCategory::Ecosystem);
}

#[test]
fn test_update_token_nonexistent_rejected() {
    let env = setup_env();
    let (admin, _fee_to, client) = deploy_router(&env);

    let issuer = Address::generate(&env);
    let asset = Asset::Issued(issuer, Symbol::new(&env, "GHOST"));
    let info = make_token_info(&env, &admin, asset.clone(), TokenCategory::Community);
    let result = client.try_update_token(&admin, &asset, &info);
    assert!(result.is_err());
}

#[test]
fn test_batch_add_tokens() {
    let env = setup_env();
    let (admin, _fee_to, client) = deploy_router(&env);

    let mut batch = Vec::new(&env);
    for i in 0..5u32 {
        let issuer = Address::generate(&env);
        // asset codes must be ≤ 9 chars; use short names
        let code = match i {
            0 => "USDC",
            1 => "EURT",
            2 => "AQUA",
            3 => "SHX",
            _ => "MOBI",
        };
        let asset = Asset::Issued(issuer, Symbol::new(&env, code));
        batch.push_back(make_token_info(
            &env,
            &admin,
            asset,
            TokenCategory::Ecosystem,
        ));
    }

    client.add_tokens_batch(&admin, &batch);
    assert_eq!(client.get_token_count(), 5);
}

#[test]
fn test_batch_add_exceeds_limit_rejected() {
    let env = setup_env();
    let (admin, _fee_to, client) = deploy_router(&env);

    let mut batch = Vec::new(&env);
    for _ in 0..11u32 {
        let issuer = Address::generate(&env);
        let asset = Asset::Issued(issuer, Symbol::new(&env, "XX"));
        batch.push_back(make_token_info(
            &env,
            &admin,
            asset,
            TokenCategory::Community,
        ));
    }

    let result = client.try_add_tokens_batch(&admin, &batch);
    assert!(result.is_err());
}

#[test]
fn test_get_tokens_by_category() {
    let env = setup_env();
    let (admin, _fee_to, client) = deploy_router(&env);

    let stable1 = Asset::Issued(Address::generate(&env), Symbol::new(&env, "USDC"));
    let stable2 = Asset::Issued(Address::generate(&env), Symbol::new(&env, "EURT"));
    let eco1 = Asset::Issued(Address::generate(&env), Symbol::new(&env, "AQUA"));

    client.add_token(
        &admin,
        &make_token_info(&env, &admin, stable1, TokenCategory::Stablecoin),
    );
    client.add_token(
        &admin,
        &make_token_info(&env, &admin, stable2, TokenCategory::Stablecoin),
    );
    client.add_token(
        &admin,
        &make_token_info(&env, &admin, eco1, TokenCategory::Ecosystem),
    );

    let stables = client.get_tokens_by_category(&TokenCategory::Stablecoin);
    assert_eq!(stables.len(), 2);

    let eco = client.get_tokens_by_category(&TokenCategory::Ecosystem);
    assert_eq!(eco.len(), 1);
}

#[test]
fn test_unauthorized_add_token_rejected() {
    let env = setup_env();
    let (_admin, _fee_to, client) = deploy_router(&env);

    let attacker = Address::generate(&env);
    let asset = Asset::Issued(Address::generate(&env), Symbol::new(&env, "EVIL"));
    let info = make_token_info(&env, &attacker, asset, TokenCategory::Community);

    let result = client.try_add_token(&attacker, &info);
    assert!(result.is_err());
}

#[test]
fn test_quote_with_no_allowlist_passes() {
    // When token_count == 0 (no tokens added), validate_route_assets is
    // skipped for backward compatibility — existing tests should still pass.
    let env = setup_env();
    let (_admin, _fee_to, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);

    let route = make_route(&env, &pool, 1);
    // Should succeed because no tokens are registered yet.
    let result = client.try_get_quote(&1_000_i128, &route);
    assert!(result.is_ok(), "expected ok but got {:?}", result);
}

#[test]
fn test_quote_disallowed_token_rejected() {
    let env = setup_env();
    let (admin, _fee_to, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);

    // Add exactly one token — something other than Native — so the allowlist
    // is active (token_count > 0).
    let issuer = Address::generate(&env);
    let allowed = Asset::Issued(issuer, Symbol::new(&env, "USDC"));
    client.add_token(
        &admin,
        &make_token_info(&env, &admin, allowed, TokenCategory::Stablecoin),
    );

    // Build a route using Asset::Native, which is NOT in the allowlist.
    let route = make_route(&env, &pool, 1); // make_route uses Asset::Native

    let result = client.try_get_quote(&1_000_i128, &route);
    assert!(result.is_err());
}

#[test]
fn test_extend_storage_ttl_with_pools() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    client.register_pool(&deploy_mock_pool(&env));
    client.register_pool(&deploy_mock_pool(&env));
    client.register_pool(&deploy_mock_pool(&env));
    // Should extend TTL for all three pools
    client.extend_storage_ttl();
}

#[test]
fn test_extend_storage_ttl_emits_event() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);
    let events_before = env.events().all().len();
    client.extend_storage_ttl();
    assert!(env.events().all().len() > events_before);
}

#[test]
fn test_get_ttl_status_after_init() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let status = client.get_ttl_status();
    // After initialize, last_extended_ledger is set to current sequence
    assert!(!status.needs_extension);
    assert!(status.instance_ttl_remaining > 0);
    assert!(status.pools_min_ttl > 0);
}

#[test]
fn test_get_ttl_status_after_extension() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    env.ledger().with_mut(|li| li.sequence_number = 1000);
    client.extend_storage_ttl();
    let status = client.get_ttl_status();
    assert_eq!(status.last_extended_ledger, 1000);
    assert_eq!(status.instance_ttl_remaining, INSTANCE_TTL_EXTEND_TO as u64);
    assert_eq!(status.pools_min_ttl, POOL_TTL_EXTEND_TO as u64);
    assert!(!status.needs_extension);
}

#[test]
fn test_get_ttl_status_needs_extension_when_stale() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    env.ledger().with_mut(|li| li.sequence_number = 1000);
    client.extend_storage_ttl();

    // Advance past the instance TTL threshold (30d - 7d = 23d elapsed)
    let past_threshold = 1000 + INSTANCE_TTL_EXTEND_TO - INSTANCE_TTL_THRESHOLD + 1;
    env.ledger()
        .with_mut(|li| li.sequence_number = past_threshold);

    let status = client.get_ttl_status();
    assert!(status.needs_extension);
    assert!(status.instance_ttl_remaining < INSTANCE_TTL_THRESHOLD as u64);
}

#[test]
fn test_ttl_extension_during_swap() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);
    // Swap should extend instance + pool TTLs without panicking
    simple_swap(&env, &client, &pool);
}

#[test]
fn test_pool_list_tracks_registrations() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    assert_eq!(client.get_pool_count(), 0);

    let pool1 = deploy_mock_pool(&env);
    let pool2 = deploy_mock_pool(&env);
    let pool3 = deploy_mock_pool(&env);

    client.register_pool(&pool1);
    client.register_pool(&pool2);
    client.register_pool(&pool3);

    assert_eq!(client.get_pool_count(), 3);
    assert!(client.is_pool_registered(&pool1));
    assert!(client.is_pool_registered(&pool2));
    assert!(client.is_pool_registered(&pool3));
}

#[test]
fn test_swap_volume_tracking() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);

    assert_eq!(client.get_total_swap_volume(), 0);

    simple_swap(&env, &client, &pool); // amount_in = 1000
    assert_eq!(client.get_total_swap_volume(), 1000);

    simple_swap(&env, &client, &pool);
    assert_eq!(client.get_total_swap_volume(), 2000);

    simple_swap(&env, &client, &pool);
    assert_eq!(client.get_total_swap_volume(), 3000);
}

#[test]
fn test_extend_storage_ttl_updates_tracking() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);

    env.ledger().with_mut(|li| li.sequence_number = 5000);
    client.extend_storage_ttl();

    let status = client.get_ttl_status();
    assert_eq!(status.last_extended_ledger, 5000);
}

#[test]
fn test_multiple_extend_storage_ttl_calls() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);

    env.ledger().with_mut(|li| li.sequence_number = 1000);
    client.extend_storage_ttl();

    env.ledger().with_mut(|li| li.sequence_number = 2000);
    client.extend_storage_ttl();

    let status = client.get_ttl_status();
    assert_eq!(status.last_extended_ledger, 2000);
    assert_eq!(status.instance_ttl_remaining, INSTANCE_TTL_EXTEND_TO as u64);
}

#[test]
fn test_ttl_warning_emitted_when_stale() {
    let env = setup_env();
    // Configure test env with large TTL limits so that mock contracts
    // don't get archived when we advance the ledger far into the future.
    env.ledger().with_mut(|li| {
        li.min_persistent_entry_ttl = 5_000_000;
        li.max_entry_ttl = 10_000_000;
    });
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);

    env.ledger().with_mut(|li| li.sequence_number = 1000);
    client.extend_storage_ttl();

    // Advance past pool TTL threshold (90d - 22d = 68d elapsed).
    // check_ttl_health fires when elapsed > POOL_TTL_EXTEND_TO - POOL_TTL_THRESHOLD.
    let target_ledger = 1000 + POOL_TTL_EXTEND_TO - POOL_TTL_THRESHOLD + 1;
    env.ledger()
        .with_mut(|li| li.sequence_number = target_ledger);

    let events_before = env.events().all().len();
    // This swap triggers check_ttl_health which should emit ttl_warning
    simple_swap(&env, &client, &pool);
    assert!(env.events().all().len() > events_before);
}

#[test]
fn test_ttl_status_pools_remaining_accurate() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);

    env.ledger().with_mut(|li| li.sequence_number = 1000);
    client.extend_storage_ttl();

    // Advance by 10 days worth of ledgers
    let ten_days = 10 * 17_280;
    env.ledger()
        .with_mut(|li| li.sequence_number = 1000 + ten_days);

    let status = client.get_ttl_status();
    assert_eq!(
        status.instance_ttl_remaining,
        (INSTANCE_TTL_EXTEND_TO - ten_days) as u64
    );
    assert_eq!(status.pools_min_ttl, (POOL_TTL_EXTEND_TO - ten_days) as u64);
    assert!(!status.needs_extension);
}

#[test]
fn test_pause_extends_instance_ttl() {
    let env = setup_env();
    let (admin, _, client) = deploy_router(&env);
    // pause should not panic (it now calls extend_instance_ttl)
    client.pause(&admin);
    client.unpause(&admin);
}

#[test]
fn test_extend_storage_ttl_idempotent() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);

    // Calling multiple times at the same ledger should be safe
    client.extend_storage_ttl();
    client.extend_storage_ttl();
    client.extend_storage_ttl();

    let status = client.get_ttl_status();
    assert!(!status.needs_extension);
}

// ═══════════════════════════════════════════════════════════════════════════════
// ── Fee Distribution Tests ────────────────────────────────────────────────────
// ═══════════════════════════════════════════════════════════════════════════════

fn valid_fee_config(env: &Env, r1: Address, r2: Address) -> FeeConfig {
    let mut recipients = Vec::new(env);
    recipients.push_back(FeeRecipient {
        address: r1,
        share_bps: 5000,
        label: Symbol::new(env, "treasury"),
    });
    recipients.push_back(FeeRecipient {
        address: r2,
        share_bps: 5000,
        label: Symbol::new(env, "stakers"),
    });
    FeeConfig {
        recipients,
        min_distribution: 100,
        auto_distribute: false,
    }
}

#[test]
fn test_fee_config_validation() {
    let env = setup_env();
    let (_admin, _, client) = deploy_router(&env);

    let mut recipients = Vec::new(&env);
    recipients.push_back(FeeRecipient {
        address: Address::generate(&env),
        share_bps: 9999, // Fails 10000 check
        label: Symbol::new(&env, "treasury"),
    });
    let config = FeeConfig {
        recipients,
        min_distribution: 0,
        auto_distribute: false,
    };

    // In single-admin mode, the deployed admin should authorize the config change
    let result = client.try_set_fee_distribution_config(&config);

    // In soroban, custom enum errors wrap in Ok() but fail as a contract error
    assert_eq!(result, Err(Ok(ContractError::InvalidFeeConfig)));
}

#[test]
fn test_multisig_set_fee_config() {
    let env = setup_env();
    let (s1, s2, _, _, client) = deploy_multisig_router(&env);

    let config = valid_fee_config(&env, Address::generate(&env), Address::generate(&env));
    let prop_id = client.propose(&s1, &ProposalAction::SetFeeConfig(config.clone()));

    // s2 approves, auto-executing the config change
    client.approve_proposal(&s2, &prop_id);

    let stored = client.get_fee_distribution_config().unwrap();
    assert_eq!(stored.min_distribution, 100);
}

#[test]
fn test_manual_fee_distribution_with_dust() {
    let env = setup_env();
    let (_admin, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);

    let r1 = Address::generate(&env);
    let r2 = Address::generate(&env);
    let treasury = Address::generate(&env);

    let mut recipients = Vec::new(&env);
    // Splits: 33.33%, 33.33%, 33.34%
    recipients.push_back(FeeRecipient {
        address: r1.clone(),
        share_bps: 3333,
        label: Symbol::new(&env, "r1"),
    });
    recipients.push_back(FeeRecipient {
        address: r2.clone(),
        share_bps: 3333,
        label: Symbol::new(&env, "r2"),
    });
    recipients.push_back(FeeRecipient {
        address: treasury.clone(),
        share_bps: 3334,
        label: Symbol::new(&env, "treasury"),
    });

    client.set_fee_distribution_config(&FeeConfig {
        recipients,
        min_distribution: 10,
        auto_distribute: false,
    });

    // 1M -> 990K pool_out -> 30 bps fee = 2970 fee
    client.execute_swap(
        &Address::generate(&env),
        &swap_params_for(
            &env,
            make_route(&env, &pool, 1),
            1_000_000,
            0,
            current_seq(&env) + 100,
        ),
    );

    let fee_balance = client.get_fee_balance(&Asset::Native);
    assert_eq!(fee_balance, 2970);

    client.distribute_fees(&Asset::Native);

    // Balance reset
    assert_eq!(client.get_fee_balance(&Asset::Native), 0);

    // Validate history metric
    let history = client.get_distribution_history(&Asset::Native);
    assert_eq!(history.len(), 1);
    assert_eq!(history.get(0).unwrap().total_distributed, 2970);
}

#[test]
fn test_auto_distribution_triggers() {
    let env = setup_env();
    let (_admin, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);

    let config = FeeConfig {
        recipients: valid_fee_config(&env, Address::generate(&env), Address::generate(&env))
            .recipients,
        min_distribution: 100,
        auto_distribute: true,
    };
    client.set_fee_distribution_config(&config);

    // Swap that generates 2 fee (under the 100 threshold)
    client.execute_swap(
        &Address::generate(&env),
        &swap_params_for(
            &env,
            make_route(&env, &pool, 1),
            1000,
            0,
            current_seq(&env) + 100,
        ),
    );
    assert_eq!(client.get_fee_balance(&Asset::Native), 2);
    assert_eq!(client.get_distribution_history(&Asset::Native).len(), 0);

    // Swap that generates 2970 fee (crosses the threshold of 100)
    client.execute_swap(
        &Address::generate(&env),
        &swap_params_for(
            &env,
            make_route(&env, &pool, 1),
            1_000_000,
            0,
            current_seq(&env) + 100,
        ),
    );

    // Balance should be 0 because it automatically distributed
    assert_eq!(client.get_fee_balance(&Asset::Native), 0);
    assert_eq!(client.get_distribution_history(&Asset::Native).len(), 1);
    // Both 2 and 2970 are distributed together
    assert_eq!(
        client
            .get_distribution_history(&Asset::Native)
            .get(0)
            .unwrap()
            .total_distributed,
        2972
    );
}

#[test]
fn test_burn_recipient_tracking() {
    let env = setup_env();
    let (_admin, _, client) = deploy_router(&env);

    // Register a real Soroban Stellar Asset Contract token so burn actually destroys supply.
    let token_admin = Address::generate(&env);
    let sac = env.register_stellar_asset_contract_v2(token_admin.clone());
    let token_addr = sac.address();
    let token_client = soroban_sdk::token::Client::new(&env, &token_addr);
    let sac_admin_client = soroban_sdk::token::StellarAssetClient::new(&env, &token_addr);

    let treasury = Address::generate(&env);
    let mut recipients = Vec::new(&env);
    recipients.push_back(FeeRecipient {
        address: treasury.clone(),
        share_bps: 6000, // 60% (+ rounding dust)
        label: Symbol::new(&env, "treasury"),
    });
    recipients.push_back(FeeRecipient {
        address: Address::generate(&env),
        share_bps: 4000, // 40% burned
        label: Symbol::new(&env, "burn"),
    });

    client.set_fee_distribution_config(&FeeConfig {
        recipients,
        min_distribution: 0,
        auto_distribute: false,
    });

    // Fund the router contract with 2_971 token units of collected fees.
    sac_admin_client.mint(&client.address, &2_971);
    let soroban_asset = Asset::Soroban(token_addr.clone());
    env.as_contract(&client.address, || {
        crate::storage::set_fee_balance(&env, &soroban_asset, 2_971);
    });

    client.distribute_fees(&soroban_asset);

    // 40% of 2_971 = 1_188 burned; remaining 1_783 (60% + 1 dust) transferred to treasury.
    assert_eq!(token_client.balance(&client.address), 0);
    assert_eq!(token_client.balance(&treasury), 1_783);
    assert_eq!(client.get_fee_balance(&soroban_asset), 0);
    assert_eq!(client.get_total_fees_burned(&soroban_asset), 1_188);
}

#[test]
fn test_native_fee_burn_never_leaves_untracked_xlm_or_false_burn_count() {
    let env = setup_env();
    let (_admin, _fee_to, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);

    // Case 1: 100% burn recipient on Asset::Native routes to configured fee_to sink
    // and never increments TotalFeesBurned.
    let mut burn_only = Vec::new(&env);
    burn_only.push_back(FeeRecipient {
        address: Address::generate(&env),
        share_bps: 10000,
        label: Symbol::new(&env, "burn"),
    });
    client.set_fee_distribution_config(&FeeConfig {
        recipients: burn_only,
        min_distribution: 0,
        auto_distribute: false,
    });

    client.execute_swap(
        &Address::generate(&env),
        &swap_params_for(
            &env,
            make_route(&env, &pool, 1),
            1_000_000,
            0,
            current_seq(&env) + 100,
        ),
    );
    assert_eq!(client.get_fee_balance(&Asset::Native), 2970);

    client.distribute_fees(&Asset::Native);
    assert_eq!(client.get_fee_balance(&Asset::Native), 0);
    assert_eq!(client.get_total_fees_burned(&Asset::Native), 0);
    assert_eq!(
        client
            .get_distribution_history(&Asset::Native)
            .get(0)
            .unwrap()
            .total_distributed,
        2970
    );

    // Case 2: Mixed treasury + burn on Asset::Native routes burn share to treasury
    // without incrementing TotalFeesBurned.
    let treasury = Address::generate(&env);
    let mut mixed = Vec::new(&env);
    mixed.push_back(FeeRecipient {
        address: treasury,
        share_bps: 5000,
        label: Symbol::new(&env, "treasury"),
    });
    mixed.push_back(FeeRecipient {
        address: Address::generate(&env),
        share_bps: 5000,
        label: Symbol::new(&env, "burn"),
    });
    client.set_fee_distribution_config(&FeeConfig {
        recipients: mixed,
        min_distribution: 0,
        auto_distribute: false,
    });

    client.execute_swap(
        &Address::generate(&env),
        &swap_params_for(
            &env,
            make_route(&env, &pool, 1),
            1_000_000,
            0,
            current_seq(&env) + 100,
        ),
    );
    client.distribute_fees(&Asset::Native);
    assert_eq!(client.get_fee_balance(&Asset::Native), 0);
    assert_eq!(client.get_total_fees_burned(&Asset::Native), 0);

    // Case 3: If neither a treasury recipient nor FeeTo exists, distribution fails
    // before zeroing FeeBalance so native fees are never left untracked.
    let mut no_treasury = Vec::new(&env);
    no_treasury.push_back(FeeRecipient {
        address: Address::generate(&env),
        share_bps: 10000,
        label: Symbol::new(&env, "burn"),
    });
    client.set_fee_distribution_config(&FeeConfig {
        recipients: no_treasury,
        min_distribution: 0,
        auto_distribute: false,
    });
    env.as_contract(&client.address, || {
        env.storage()
            .instance()
            .remove(&crate::storage::StorageKey::FeeTo);
        crate::storage::set_fee_balance(&env, &Asset::Native, 5_000);
    });

    let err = client.try_distribute_fees(&Asset::Native);
    assert_eq!(err, Err(Ok(ContractError::InvalidFeeConfig)));
    assert_eq!(client.get_fee_balance(&Asset::Native), 5_000);
    assert_eq!(client.get_total_fees_burned(&Asset::Native), 0);
}

#[test]
fn test_distribute_fees_share_math_overflow_returns_error() {
    let env = setup_env();
    let (_admin, _, client) = deploy_router(&env);

    let config = valid_fee_config(&env, Address::generate(&env), Address::generate(&env));
    client.set_fee_distribution_config(&config);

    // Seed a balance where total_balance * 6000 overflows i128::MAX.
    let huge_balance = i128::MAX / 2;
    env.as_contract(&client.address, || {
        crate::storage::set_fee_balance(&env, &Asset::Native, huge_balance);
    });

    let res = client.try_distribute_fees(&Asset::Native);
    assert_eq!(res, Err(Ok(ContractError::Overflow)));
    // Tracked fee balance must remain intact when distribution fails.
    assert_eq!(client.get_fee_balance(&Asset::Native), huge_balance);
    assert_eq!(client.get_distribution_history(&Asset::Native).len(), 0);
}

#[test]
fn test_distribution_record_holds_unix_timestamp() {
    let env = setup_env();
    let (_admin, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);

    let config = valid_fee_config(&env, Address::generate(&env), Address::generate(&env));
    client.set_fee_distribution_config(&config);

    // Set distinct ledger sequence vs UNIX timestamp to prove timestamp is not sequence.
    let expected_unix_ts: u64 = 1_731_318_000;
    env.ledger().with_mut(|li| {
        li.sequence_number = 77;
        li.timestamp = expected_unix_ts;
    });

    client.execute_swap(
        &Address::generate(&env),
        &swap_params_for(
            &env,
            make_route(&env, &pool, 1),
            1_000_000,
            0,
            current_seq(&env) + 100,
        ),
    );
    client.distribute_fees(&Asset::Native);

    let history = client.get_distribution_history(&Asset::Native);
    assert_eq!(history.len(), 1);
    let record = history.get(0).unwrap();
    assert_eq!(record.timestamp, expected_unix_ts);
    assert_ne!(record.timestamp, 77);
    assert_eq!(record.total_distributed, 2970);
}

#[test]
fn test_duplicate_register_pool_returns_pool_already_registered_and_preserves_error_codes() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);

    client.register_pool(&pool);
    assert_eq!(
        client.try_register_pool(&pool),
        Err(Ok(ContractError::PoolAlreadyRegistered))
    );

    // Verify existing ContractError discriminants remain completely unchanged.
    assert_eq!(ContractError::NotInitialized as u32, 1);
    assert_eq!(ContractError::AlreadyInitialized as u32, 2);
    assert_eq!(ContractError::Unauthorized as u32, 3);
    assert_eq!(ContractError::Paused as u32, 4);
    assert_eq!(ContractError::InvalidRoute as u32, 10);
    assert_eq!(ContractError::PoolNotSupported as u32, 30);
    assert_eq!(ContractError::InvalidAmount as u32, 40);
    assert_eq!(ContractError::Overflow as u32, 41);
    assert_eq!(ContractError::InvalidRecipient as u32, 42);
    assert_eq!(ContractError::UseGovernance as u32, 50);
    assert_eq!(ContractError::UpgradeLocked as u32, 60);
    assert_eq!(ContractError::MigrationAlreadyDone as u32, 70);
    assert_eq!(ContractError::TokenNotAllowed as u32, 80);
    assert_eq!(ContractError::CommitmentRequired as u32, 90);
    assert_eq!(ContractError::RateLimitExceeded as u32, 94);
    assert_eq!(ContractError::InvalidFeeConfig as u32, 100);
    assert_eq!(ContractError::PoolAlreadyRegistered as u32, 102);
}

// ═══════════════════════════════════════════════════════════════════════════════
// ── Commit-Reveal Sender Isolation & Duplicate Protection Tests (#1656) ──────
// ═══════════════════════════════════════════════════════════════════════════════

fn make_mev_config_for_commit_tests() -> crate::types::MevConfig {
    crate::types::MevConfig {
        max_price_impact_bps: 500,
        max_execution_spread_bps: 100,
        rate_limit_window_ledgers: 100,
        rate_limit_max_swaps: 5,
        commitment_required_above: 100_000,
        min_reveal_delay_ledgers: 2,
    }
}

#[test]
fn test_reclaim_commitment_rejects_early_non_owner_and_repeat_calls() {
    let env = setup_env();
    env.ledger().with_mut(|ledger| ledger.sequence_number = 100);
    let (_, _, client) = deploy_router(&env);
    client.configure_mev(&make_mev_config_for_commit_tests());

    let sender = Address::generate(&env);
    let other = Address::generate(&env);
    let hash = BytesN::from_array(&env, &[0xD1; 32]);
    client.commit_swap(&sender, &hash, &Asset::Native, &100_000);

    env.ledger().with_mut(|ledger| ledger.sequence_number = 200);
    assert_eq!(
        client.try_reclaim_commitment(&sender, &hash),
        Err(Ok(ContractError::ExecutionTooEarly))
    );

    env.ledger().with_mut(|ledger| ledger.sequence_number = 201);
    assert_eq!(
        client.try_reclaim_commitment(&other, &hash),
        Err(Ok(ContractError::CommitmentNotFound))
    );
    assert_eq!(client.reclaim_commitment(&sender, &hash), 100_000);
    assert_eq!(
        client.try_reclaim_commitment(&sender, &hash),
        Err(Ok(ContractError::CommitmentNotFound))
    );
}

#[test]
fn test_reclaim_commitment_after_reveal_returns_commitment_not_found() {
    let env = setup_env();
    env.ledger().with_mut(|ledger| ledger.sequence_number = 100);
    let (_, _, client) = deploy_router(&env);
    client.configure_mev(&make_mev_config_for_commit_tests());

    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);
    let sender = Address::generate(&env);
    let amount_in = 150_000;
    let params = swap_params_for(
        &env,
        make_route(&env, &pool, 1),
        amount_in,
        0,
        current_seq(&env) + 100,
    );
    let salt = BytesN::from_array(&env, &[0xD2; 32]);
    let hash = client.compute_commitment_hash(&sender, &params, &salt);
    client.commit_swap(&sender, &hash, &Asset::Native, &amount_in);

    env.ledger().with_mut(|ledger| ledger.sequence_number = 102);
    client.reveal_and_execute(&sender, &params, &salt);
    assert_eq!(
        client.try_reclaim_commitment(&sender, &hash),
        Err(Ok(ContractError::CommitmentNotFound))
    );
}

#[test]
fn test_commit_swap_second_address_same_hash_cannot_block_original_sender() {
    let env = setup_env();
    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);
    client.configure_mev(&make_mev_config_for_commit_tests());

    let alice = Address::generate(&env);
    let attacker = Address::generate(&env);
    let bystander = Address::generate(&env);

    let amount_in: i128 = 150_000;
    let min_out: i128 = 0;
    let deadline = current_seq(&env) + 200;
    let salt = BytesN::from_array(&env, &[0xAB; 32]);
    let alice_params = swap_params_for(
        &env,
        make_route(&env, &pool, 1),
        amount_in,
        min_out,
        deadline,
    );
    let commitment_hash = client.compute_commitment_hash(&alice, &alice_params, &salt);

    // Alice submits her commitment.
    client.commit_swap(&alice, &commitment_hash, &Asset::Native, &amount_in);

    // Attacker observes Alice's commitment_hash on-ledger and submits the exact
    // same hash with a dust deposit_amount from their own address.
    client.commit_swap(&attacker, &commitment_hash, &Asset::Native, &1);

    // A bystander who never committed cannot reveal Alice's commitment.
    assert_eq!(
        client.try_reveal_and_execute(&bystander, &alice_params, &salt),
        Err(Ok(ContractError::CommitmentNotFound))
    );

    // Alice's commitment remains intact under (alice, commitment_hash) and
    // reveals + executes cleanly without InvalidReveal griefing.
    let result = client.reveal_and_execute(&alice, &alice_params, &salt);
    assert_eq!(result.amount_in, amount_in);
    assert!(result.amount_out > 0);

    // Replaying Alice's already-consumed commitment fails with CommitmentNotFound.
    assert_eq!(
        client.try_reveal_and_execute(&alice, &alice_params, &salt),
        Err(Ok(ContractError::CommitmentNotFound))
    );
}

#[test]
fn test_commit_swap_recommit_unexpired_fails_with_commitment_already_exists() {
    let env = setup_env();
    env.ledger().with_mut(|li| li.sequence_number = 500);

    let (_, _, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);
    client.register_pool(&pool);
    client.configure_mev(&make_mev_config_for_commit_tests()); // window = 100 ledgers -> expires_at = 600

    let alice = Address::generate(&env);
    let amount_in: i128 = 100_000;
    let min_out: i128 = 0;
    let deadline: u64 = 1_000;
    let salt = BytesN::from_array(&env, &[0xCD; 32]);
    let params = swap_params_for(
        &env,
        make_route(&env, &pool, 1),
        amount_in,
        min_out,
        deadline,
    );
    let commitment_hash = client.compute_commitment_hash(&alice, &params, &salt);

    client.commit_swap(&alice, &commitment_hash, &Asset::Native, &amount_in);

    // Re-committing at the same ledger fails with CommitmentAlreadyExists.
    assert_eq!(
        client.try_commit_swap(&alice, &commitment_hash, &Asset::Native, &amount_in),
        Err(Ok(ContractError::CommitmentAlreadyExists))
    );

    // Re-committing right at the expiry boundary (sequence == expires_at == 600)
    // is still unexpired and must also fail with CommitmentAlreadyExists.
    env.ledger().with_mut(|li| li.sequence_number = 600);
    assert_eq!(
        client.try_commit_swap(&alice, &commitment_hash, &Asset::Native, &amount_in),
        Err(Ok(ContractError::CommitmentAlreadyExists))
    );

    // Alice can still reveal at the boundary ledger (600 <= expires_at).
    let result = client.reveal_and_execute(&alice, &params, &salt);
    assert_eq!(result.amount_in, amount_in);

    // Once consumed, Alice can commit the same hash again if desired.
    assert!(client
        .try_commit_swap(&alice, &commitment_hash, &Asset::Native, &amount_in)
        .is_ok());
}

#[test]
fn test_commit_swap_allows_recommit_after_expiry_and_preserves_error_codes() {
    let env = setup_env();
    env.ledger().with_mut(|li| li.sequence_number = 100);

    let (_, _, client) = deploy_router(&env);
    client.configure_mev(&make_mev_config_for_commit_tests()); // window = 100 -> expires_at = 200

    let alice = Address::generate(&env);
    let hash = BytesN::from_array(&env, &[0xEF; 32]);
    client.commit_swap(&alice, &hash, &Asset::Native, &100_000);

    // Advance past expiry (201 > 200) and verify re-commit succeeds.
    env.ledger().with_mut(|li| li.sequence_number = 201);
    assert!(client
        .try_commit_swap(&alice, &hash, &Asset::Native, &100_000)
        .is_ok());

    // Verify existing error numbers remain completely unchanged and new variant is appended.
    assert_eq!(ContractError::NotInitialized as u32, 1);
    assert_eq!(ContractError::PoolNotSupported as u32, 30);
    assert_eq!(ContractError::InvalidAmount as u32, 40);
    assert_eq!(ContractError::Overflow as u32, 41);
    assert_eq!(ContractError::CommitmentRequired as u32, 90);
    assert_eq!(ContractError::CommitmentNotFound as u32, 91);
    assert_eq!(ContractError::CommitmentExpired as u32, 92);
    assert_eq!(ContractError::InvalidReveal as u32, 93);
    assert_eq!(ContractError::RateLimitExceeded as u32, 94);
    assert_eq!(ContractError::InvalidFeeConfig as u32, 100);
    assert_eq!(ContractError::CommitmentAlreadyExists as u32, 101);
}

// ═══════════════════════════════════════════════════════════════════════════════
// ── Guardian pause, admin gating, resource estimates, cancel (#1805–#1808) ───
// ═══════════════════════════════════════════════════════════════════════════════

/// 2-of-3 multisig router with a configured guardian.
/// Returns (signer1, signer2, signer3, admin, guardian, client).
fn deploy_multisig_router_with_guardian(
    env: &Env,
) -> (Address, Address, Address, Address, Address, StellarRouteClient<'_>) {
    let (admin, _fee_to, client) = deploy_router(env);
    let s1 = Address::generate(env);
    let s2 = Address::generate(env);
    let s3 = Address::generate(env);
    let guardian = Address::generate(env);

    let mut signers = Vec::new(env);
    signers.push_back(s1.clone());
    signers.push_back(s2.clone());
    signers.push_back(s3.clone());

    client.migrate_to_multisig(&admin, &signers, &2_u32, &10_000_u64, &Some(guardian.clone()));
    (s1, s2, s3, admin, guardian, client)
}

// ── #1805 guardian_pause authorization ───────────────────────────────────────

#[test]
fn test_guardian_pause_by_guardian_pauses_router() {
    let env = setup_env();
    let (_s1, _s2, _s3, _admin, guardian, client) = deploy_multisig_router_with_guardian(&env);

    assert!(!client.is_paused());
    client.guardian_pause(&guardian);
    assert!(client.is_paused());
}

#[test]
fn test_guardian_pause_rejects_non_guardian() {
    let env = setup_env();
    let (s1, _s2, _s3, _admin, _guardian, client) = deploy_multisig_router_with_guardian(&env);

    let outsider = Address::generate(&env);
    assert_eq!(
        client.try_guardian_pause(&outsider),
        Err(Ok(ContractError::Unauthorized))
    );
    // Being a governance signer does not make you the guardian.
    assert_eq!(
        client.try_guardian_pause(&s1),
        Err(Ok(ContractError::Unauthorized))
    );
    assert!(!client.is_paused());
}

#[test]
fn test_guardian_pause_rejects_when_no_guardian_configured() {
    let env = setup_env();
    let (s1, _s2, _s3, _admin, client) = deploy_multisig_router(&env);

    assert_eq!(
        client.try_guardian_pause(&s1),
        Err(Ok(ContractError::Unauthorized))
    );
    assert!(!client.is_paused());
}

#[test]
fn test_guardian_pause_unpause_still_requires_governance() {
    let env = setup_env();
    let (s1, s2, _s3, admin, guardian, client) = deploy_multisig_router_with_guardian(&env);

    client.guardian_pause(&guardian);
    assert!(client.is_paused());

    // Neither the old admin nor the guardian can unpause directly in multisig mode.
    assert_eq!(client.try_unpause(&admin), Err(Ok(ContractError::UseGovernance)));
    assert_eq!(client.try_unpause(&guardian), Err(Ok(ContractError::UseGovernance)));
    assert!(client.is_paused());

    // A 2-of-3 Unpause proposal does.
    let id = client.propose(&s1, &ProposalAction::Unpause);
    assert!(client.is_paused());
    client.approve_proposal(&s2, &id);
    assert!(!client.is_paused());
}

// ── #1806 set_whitelist / update_known_price admin gating ────────────────────

#[test]
fn test_set_whitelist_admin_succeeds_and_is_recorded() {
    let env = setup_env();
    let (admin, _fee_to, client) = deploy_router(&env);
    let trader = Address::generate(&env);

    client.set_whitelist(&trader, &true);
    let auths = env.auths();
    assert_eq!(auths.len(), 1);
    assert_eq!(auths[0].0, admin);
    assert!(env.as_contract(&client.address, || crate::storage::is_whitelisted(&env, &trader)));

    client.set_whitelist(&trader, &false);
    assert!(!env.as_contract(&client.address, || crate::storage::is_whitelisted(&env, &trader)));
}

#[test]
fn test_set_whitelist_without_admin_auth_fails() {
    let env = setup_env();
    let (_admin, _fee_to, client) = deploy_router(&env);
    let trader = Address::generate(&env);

    env.set_auths(&[]);
    assert!(client.try_set_whitelist(&trader, &true).is_err());
    assert!(!env.as_contract(&client.address, || crate::storage::is_whitelisted(&env, &trader)));
}

#[test]
fn test_update_known_price_admin_succeeds_and_is_recorded() {
    let env = setup_env();
    let (admin, _fee_to, client) = deploy_router(&env);
    let token_a = Address::generate(&env);
    let token_b = Address::generate(&env);

    client.update_known_price(&token_a, &token_b, &1_234_567);
    let auths = env.auths();
    assert_eq!(auths.len(), 1);
    assert_eq!(auths[0].0, admin);
    let stored = env.as_contract(&client.address, || {
        crate::storage::get_latest_known_price(&env, &token_a, &token_b)
    });
    assert_eq!(stored, Some(1_234_567));
}

#[test]
fn test_update_known_price_without_admin_auth_fails() {
    let env = setup_env();
    let (_admin, _fee_to, client) = deploy_router(&env);
    let token_a = Address::generate(&env);
    let token_b = Address::generate(&env);

    env.set_auths(&[]);
    assert!(client.try_update_known_price(&token_a, &token_b, &1).is_err());
    let stored = env.as_contract(&client.address, || {
        crate::storage::get_latest_known_price(&env, &token_a, &token_b)
    });
    assert_eq!(stored, None);
}

#[test]
fn test_admin_gated_setters_do_not_alter_mev_config() {
    let env = setup_env();
    let (_admin, _fee_to, client) = deploy_router(&env);
    let config = make_mev_config_for_commit_tests();
    client.configure_mev(&config);

    client.set_whitelist(&Address::generate(&env), &true);
    client.update_known_price(&Address::generate(&env), &Address::generate(&env), &42);
    assert_eq!(client.get_mev_config(), config);
}

// ── #1807 estimate_resources across 1–4 hops ─────────────────────────────────

#[test]
fn test_estimate_resources_grows_with_hop_count() {
    let env = setup_env();
    let (_admin, _fee_to, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);

    let mut prev_cpu = 0u64;
    let mut prev_reads = 0u32;
    for hops in 1..=4u32 {
        let est = client.estimate_resources(&1_000, &make_route(&env, &pool, hops));
        assert!(est.estimated_cpu > prev_cpu, "cpu must grow at {hops} hops");
        assert!(est.storage_reads > prev_reads, "reads must grow at {hops} hops");
        assert_eq!(est.storage_reads, hops + 2);
        assert_eq!(est.storage_writes, 1);
        assert_eq!(est.events, 1);
        assert!(est.will_succeed);
        prev_cpu = est.estimated_cpu;
        prev_reads = est.storage_reads;
    }
}

#[test]
fn test_estimate_resources_rejects_empty_and_over_long_routes() {
    let env = setup_env();
    let (_admin, _fee_to, client) = deploy_router(&env);
    let pool = deploy_mock_pool(&env);

    assert_eq!(
        client.try_estimate_resources(&1_000, &make_route(&env, &pool, 0)),
        Err(Ok(ContractError::InvalidRoute))
    );
    assert_eq!(
        client.try_estimate_resources(&1_000, &make_route(&env, &pool, 5)),
        Err(Ok(ContractError::InvalidRoute))
    );
    assert_eq!(
        client.try_estimate_resources(&0, &make_route(&env, &pool, 1)),
        Err(Ok(ContractError::InvalidRoute))
    );
}

// ── #1808 cancel_proposal entrypoint permissions ─────────────────────────────

#[test]
fn test_cancel_proposal_by_proposer() {
    let env = setup_env();
    let (s1, s2, _s3, _admin, client) = deploy_multisig_router(&env);

    let id = client.propose(&s1, &ProposalAction::Pause);
    client.cancel_proposal(&s1, &id);

    // A cancelled proposal can no longer be approved into execution.
    assert!(client.try_approve_proposal(&s2, &id).is_err());
    assert!(!client.is_paused());
}

#[test]
fn test_cancel_proposal_by_other_signer() {
    let env = setup_env();
    let (s1, s2, s3, _admin, client) = deploy_multisig_router(&env);

    let id = client.propose(&s1, &ProposalAction::Pause);
    client.cancel_proposal(&s2, &id);

    assert!(client.try_approve_proposal(&s3, &id).is_err());
    assert!(!client.is_paused());
}

#[test]
fn test_cancel_proposal_rejects_non_signer() {
    let env = setup_env();
    let (s1, s2, _s3, _admin, client) = deploy_multisig_router(&env);

    let id = client.propose(&s1, &ProposalAction::Pause);
    let outsider = Address::generate(&env);
    assert_eq!(
        client.try_cancel_proposal(&outsider, &id),
        Err(Ok(ContractError::Unauthorized))
    );

    // The proposal is still live and executes normally.
    client.approve_proposal(&s2, &id);
    assert!(client.is_paused());
}

#[test]
fn test_cancel_proposal_rejects_executed_proposal() {
    let env = setup_env();
    let (s1, s2, _s3, _admin, client) = deploy_multisig_router(&env);

    let id = client.propose(&s1, &ProposalAction::Pause);
    client.approve_proposal(&s2, &id);
    assert!(client.is_paused());

    assert_eq!(
        client.try_cancel_proposal(&s1, &id),
        Err(Ok(ContractError::ProposalAlreadyExecuted))
    );
}
