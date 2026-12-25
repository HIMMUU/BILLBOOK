-- Performance indexes for ledger integrity triggers, reports, joins, search, and cleanup

-- 1. Critical indexes for balanced-journal triggers and financial statements
CREATE INDEX IF NOT EXISTS journal_lines_entry_idx
    ON journal_lines (journal_entry_id);

CREATE INDEX IF NOT EXISTS journal_lines_account_idx
    ON journal_lines (account_id);

CREATE INDEX IF NOT EXISTS journal_entries_business_status_date_idx
    ON journal_entries (business_id, status, entry_date);

CREATE INDEX IF NOT EXISTS journal_entries_transaction_idx
    ON journal_entries (transaction_id)
    WHERE transaction_id IS NOT NULL;

-- 2. Transaction & line lookup indexes
CREATE INDEX IF NOT EXISTS transaction_lines_transaction_idx
    ON transaction_lines (transaction_id, sort_order);

CREATE INDEX IF NOT EXISTS transaction_lines_item_idx
    ON transaction_lines (item_id)
    WHERE item_id IS NOT NULL;

CREATE INDEX IF NOT EXISTS transactions_business_type_status_date_idx
    ON transactions (business_id, document_type, status, transaction_date DESC);

CREATE INDEX IF NOT EXISTS transactions_business_outstanding_idx
    ON transactions (business_id, document_type)
    WHERE status = 'finalized'
      AND (grand_total_minor - amount_paid_minor - amount_returned_minor) > 0;

-- 3. Payment & membership indexes
CREATE INDEX IF NOT EXISTS payments_business_date_idx
    ON payments (business_id, payment_date DESC, created_at DESC);

CREATE INDEX IF NOT EXISTS payment_allocations_transaction_idx
    ON payment_allocations (transaction_id);

CREATE INDEX IF NOT EXISTS memberships_user_active_idx
    ON memberships (user_id, business_id)
    WHERE deleted_at IS NULL;

-- 4. Maintenance / cleanup indexes
CREATE INDEX IF NOT EXISTS refresh_sessions_expires_idx
    ON refresh_sessions (expires_at)
    WHERE revoked_at IS NULL;

CREATE INDEX IF NOT EXISTS idempotency_records_created_idx
    ON idempotency_records (created_at);

-- 5. Trigram indexes for fast ILIKE '%...%' search
CREATE EXTENSION IF NOT EXISTS pg_trgm;

CREATE INDEX IF NOT EXISTS parties_name_trgm_idx
    ON parties USING gin (name gin_trgm_ops)
    WHERE deleted_at IS NULL;

CREATE INDEX IF NOT EXISTS items_name_trgm_idx
    ON items USING gin (name gin_trgm_ops)
    WHERE deleted_at IS NULL;

CREATE INDEX IF NOT EXISTS transactions_doc_number_trgm_idx
    ON transactions USING gin (document_number gin_trgm_ops)
    WHERE document_number IS NOT NULL;
