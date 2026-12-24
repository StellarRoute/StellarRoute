ALTER TABLE contract_swap_activity
    ADD COLUMN IF NOT EXISTS tx_hash TEXT;
