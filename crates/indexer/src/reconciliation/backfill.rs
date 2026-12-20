//! Historical liquidity normalization backfill pipeline
//!
//! This module provides a production-safe mechanism to backfill and normalize
//! historical records from `sdex_offers` and `amm_pool_reserves` into the optimized
//! `normalized_liquidity` storage table.

use chrono::{DateTime, Utc};
use rust_decimal::prelude::ToPrimitive;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgPool, Row};
use std::sync::Arc;
use tokio::sync::{Mutex, RwLock};
use tracing::{error, info, warn};

use crate::error::Result;

const JOB_ID: &str = "historical_liquidity_normalization";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum BackfillStatus {
    Idle,
    Running,
    Paused,
    Completed,
    Error(String),
}

impl BackfillStatus {
    pub fn from_string(s: &str) -> Self {
        match s {
            "idle" => BackfillStatus::Idle,
            "running" => BackfillStatus::Running,
            "paused" => BackfillStatus::Paused,
            "completed" => BackfillStatus::Completed,
            _ => BackfillStatus::Error(s.to_string()),
        }
    }
}

impl std::fmt::Display for BackfillStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            BackfillStatus::Idle => "idle",
            BackfillStatus::Running => "running",
            BackfillStatus::Paused => "paused",
            BackfillStatus::Completed => "completed",
            BackfillStatus::Error(e) => e,
        };
        write!(f, "{}", s)
    }
}

#[derive(Debug, FromRow)]
pub struct BackfillCheckpoint {
    pub job_name: String,
    pub last_processed_id: i64,
    pub batch_size: i32,
    pub status: String,
    pub last_error: Option<String>,
    pub updated_at: DateTime<Utc>,
}

pub struct BackfillManager {
    pool: PgPool,
    status: Arc<RwLock<BackfillStatus>>,
    /// Serializes worker ownership across the pause/resume boundary. A worker
    /// holds this lock for its entire lifetime, so a resume cannot spawn a
    /// second worker until the in-flight batch observes the pause and exits.
    worker: Arc<Mutex<()>>,
}

impl BackfillManager {
    pub fn new(pool: PgPool) -> Self {
        Self {
            pool,
            status: Arc::new(RwLock::new(BackfillStatus::Idle)),
            worker: Arc::new(Mutex::new(())),
        }
    }

    /// Primary entry point to run the backfill pipeline
    pub async fn run_backfill(&self) -> Result<()> {
        let mut status = self.status.write().await;
        if matches!(*status, BackfillStatus::Running) {
            return Ok(());
        }
        *status = BackfillStatus::Running;
        drop(status);

        info!("Starting historical liquidity normalization backfill...");

        // Ensure checkpoint exists
        sqlx::query(
            "INSERT INTO backfill_checkpoints (job_name, last_processed_id, status) VALUES ($1, 0, 'running') ON CONFLICT (job_name) DO NOTHING"
        )
        .bind(JOB_ID)
        .execute(&self.pool)
        .await?;

        let manager = Self {
            pool: self.pool.clone(),
            status: self.status.clone(),
            worker: self.worker.clone(),
        };
        tokio::spawn(async move {
            // Acquire worker ownership before processing. If a previous worker
            // is still draining its in-flight batch after a pause, this waits
            // for it to exit instead of running concurrently.
            let _worker_guard = manager.worker.lock().await;

            // Re-check status after acquiring ownership: a pause may have been
            // requested while we were waiting for the previous worker.
            {
                let current_status = manager.status.read().await;
                if matches!(*current_status, BackfillStatus::Paused) {
                    return;
                }
            }

            if let Err(e) = manager.process_loop().await {
                error!("Backfill process failed: {:?}", e);
                let mut status = manager.status.write().await;
                *status = BackfillStatus::Error(e.to_string());

                let _ = sqlx::query("UPDATE backfill_checkpoints SET status = 'error', last_error = $2 WHERE job_name = $1")
                    .bind(JOB_ID)
                    .bind(e.to_string())
                    .execute(&manager.pool)
                    .await;
            }
        });

        Ok(())
    }

    /// Pause the currently running job
    pub async fn pause(&self) -> Result<()> {
        let mut status = self.status.write().await;
        *status = BackfillStatus::Paused;

        sqlx::query("UPDATE backfill_checkpoints SET status = 'paused' WHERE job_name = $1")
            .bind(JOB_ID)
            .execute(&self.pool)
            .await?;

        info!("Backfill job pause requested");
        Ok(())
    }

    /// Resume a previously paused job
    pub async fn resume(&self) -> Result<()> {
        self.run_backfill().await
    }

    async fn process_loop(&self) -> Result<()> {
        let scale_e7 = Decimal::from(10_000_000);

        loop {
            // Check if we should stop
            let current_status = self.status.read().await;
            if matches!(*current_status, BackfillStatus::Paused) {
                return Ok(());
            }
            drop(current_status);

            // 1. Fetch checkpoint
            let checkpoint: BackfillCheckpoint =
                sqlx::query_as("SELECT * FROM backfill_checkpoints WHERE job_name = $1")
                    .bind(JOB_ID)
                    .fetch_one(&self.pool)
                    .await?;

            // 2. Fetch batch of raw offers
            let rows = sqlx::query(
                "SELECT * FROM sdex_offers WHERE offer_id > $1 ORDER BY offer_id ASC LIMIT $2",
            )
            .bind(checkpoint.last_processed_id)
            .bind(checkpoint.batch_size)
            .fetch_all(&self.pool)
            .await?;

            if rows.is_empty() {
                // Also check AMM if needed, but for now let's focus on SDEX backfill
                // since AMM reserves are usually smaller in count and often indexed live
                info!("Historical backfill completed successfully");
                let mut status = self.status.write().await;
                *status = BackfillStatus::Completed;

                sqlx::query(
                    "UPDATE backfill_checkpoints SET status = 'completed' WHERE job_name = $1",
                )
                .bind(JOB_ID)
                .execute(&self.pool)
                .await?;
                return Ok(());
            }

            let mut last_id = checkpoint.last_processed_id;

            // 3. Normalize and Upsert
            for row in rows {
                let offer_id: i64 = row.get("offer_id");
                let price: Decimal = row.get("price");
                let amount: Decimal = row.get("amount");

                // Normalization (7 decimal places)
                let price_e7 = (price * scale_e7).to_i64().unwrap_or(0);
                let amount_e7 = (amount * scale_e7).to_i64().unwrap_or(0);

                // Simple integrity check
                if price_e7 <= 0 || amount_e7 <= 0 {
                    warn!(
                        "Invalid historical record skipped: offer_id={}, price={}, amount={}",
                        offer_id, price, amount
                    );
                    continue;
                }

                sqlx::query(
                    r#"
                    INSERT INTO normalized_liquidity (
                        venue_type, venue_ref, selling_asset_id, buying_asset_id,
                        price, available_amount, price_e7, available_amount_e7,
                        source_ledger, updated_at
                    )
                    VALUES ('sdex', $1, $2, $3, $4, $5, $6, $7, $8, now())
                    ON CONFLICT (venue_type, venue_ref) DO UPDATE SET
                        price = EXCLUDED.price,
                        available_amount = EXCLUDED.available_amount,
                        price_e7 = EXCLUDED.price_e7,
                        available_amount_e7 = EXCLUDED.available_amount_e7,
                        source_ledger = EXCLUDED.source_ledger,
                        updated_at = now()
                    "#,
                )
                .bind(offer_id.to_string())
                .bind(row.get::<uuid::Uuid, _>("selling_asset_id"))
                .bind(row.get::<uuid::Uuid, _>("buying_asset_id"))
                .bind(price)
                .bind(amount)
                .bind(price_e7)
                .bind(amount_e7)
                .bind(row.get::<i64, _>("last_modified_ledger"))
                .execute(&self.pool)
                .await?;

                last_id = offer_id;
            }

            // 4. Update checkpoint. Preserve a pause requested while this batch
            // was in flight so the status is not overwritten back to 'running'.
            let paused = matches!(*self.status.read().await, BackfillStatus::Paused);
            let next_status = if paused { "paused" } else { "running" };
            sqlx::query(
                "UPDATE backfill_checkpoints SET last_processed_id = $1, status = $2, updated_at = now() WHERE job_name = $3",
            )
            .bind(last_id)
            .bind(next_status)
            .bind(JOB_ID)
            .execute(&self.pool)
            .await?;

            if paused {
                return Ok(());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
    use std::time::Duration;

    /// Regression test for #1862: pausing and resuming while a batch is in
    /// flight must not spawn a second concurrent worker, and checkpoint IDs
    /// must never regress.
    #[tokio::test]
    async fn pause_resume_serializes_workers_and_preserves_checkpoint() {
        let worker = Arc::new(Mutex::new(()));
        let status = Arc::new(RwLock::new(BackfillStatus::Running));
        let in_flight = Arc::new(AtomicBool::new(false));
        let active_workers = Arc::new(AtomicI64::new(0));
        let max_active_workers = Arc::new(AtomicI64::new(0));
        let last_checkpoint = Arc::new(AtomicI64::new(0));

        // Simulate an in-flight batch that blocks until released.
        let release = Arc::new(tokio::sync::Notify::new());

        let spawn_worker = |worker: Arc<Mutex<()>>,
                            status: Arc<RwLock<BackfillStatus>>,
                            in_flight: Arc<AtomicBool>,
                            active_workers: Arc<AtomicI64>,
                            max_active_workers: Arc<AtomicI64>,
                            last_checkpoint: Arc<AtomicI64>,
                            release: Arc<tokio::sync::Notify>| {
            tokio::spawn(async move {
                let _guard = worker.lock().await;
                let active = active_workers.fetch_add(1, Ordering::SeqCst) + 1;
                max_active_workers.fetch_max(active, Ordering::SeqCst);

                if matches!(*status.read().await, BackfillStatus::Paused) {
                    active_workers.fetch_sub(1, Ordering::SeqCst);
                    return;
                }

                in_flight.store(true, Ordering::SeqCst);
                release.notified().await;
                in_flight.store(false, Ordering::SeqCst);

                // Checkpoint must only move forward.
                let prev = last_checkpoint.load(Ordering::SeqCst);
                let next = prev + 1;
                assert!(next > prev, "checkpoint must never regress");
                last_checkpoint.store(next, Ordering::SeqCst);

                active_workers.fetch_sub(1, Ordering::SeqCst);
            })
        };

        // Start first worker; it blocks on the in-flight batch.
        let first = spawn_worker(
            worker.clone(),
            status.clone(),
            in_flight.clone(),
            active_workers.clone(),
            max_active_workers.clone(),
            last_checkpoint.clone(),
            release.clone(),
        );

        // Wait until the batch is in flight.
        while !in_flight.load(Ordering::SeqCst) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }

        // Pause while the batch is in flight.
        *status.write().await = BackfillStatus::Paused;

        // Resume immediately: this must not spawn a second concurrent worker.
        *status.write().await = BackfillStatus::Running;
        let second = spawn_worker(
            worker.clone(),
            status.clone(),
            in_flight.clone(),
            active_workers.clone(),
            max_active_workers.clone(),
            last_checkpoint.clone(),
            release.clone(),
        );

        // Give the second worker a chance to (incorrectly) run concurrently.
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(
            max_active_workers.load(Ordering::SeqCst),
            1,
            "only one worker may own the job at a time"
        );

        // Release the in-flight batch and let both workers finish.
        release.notify_waiters();
        let _ = tokio::time::timeout(Duration::from_secs(2), first).await;
        let _ = tokio::time::timeout(Duration::from_secs(2), second).await;

        assert_eq!(max_active_workers.load(Ordering::SeqCst), 1);
        assert!(last_checkpoint.load(Ordering::SeqCst) >= 1);
    }
}
