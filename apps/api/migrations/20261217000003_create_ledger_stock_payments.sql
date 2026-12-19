CREATE TABLE stock_ledger (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    business_id UUID NOT NULL REFERENCES businesses(id),
    item_id UUID NOT NULL REFERENCES items(id),
    godown_id UUID,
    movement_type VARCHAR(32) NOT NULL,
    quantity_change_minor BIGINT NOT NULL,
    rate_minor BIGINT,
    transaction_id UUID REFERENCES transactions(id),
    batch_id UUID,
    serial_number VARCHAR(200),
    movement_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    created_by UUID REFERENCES users(id)
);

CREATE INDEX stock_ledger_business_item_idx
    ON stock_ledger (business_id, item_id, movement_at);

CREATE TABLE accounts (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    business_id UUID NOT NULL REFERENCES businesses(id),
    code VARCHAR(32) NOT NULL,
    name VARCHAR(200) NOT NULL,
    account_type VARCHAR(32) NOT NULL,
    parent_id UUID REFERENCES accounts(id),
    active BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (business_id, code),
    CONSTRAINT accounts_type CHECK (
        account_type IN (
            'asset', 'liability', 'equity', 'income', 'expense',
            'cash', 'bank', 'receivable', 'payable'
        )
    )
);

CREATE TABLE journal_entries (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    business_id UUID NOT NULL REFERENCES businesses(id),
    transaction_id UUID REFERENCES transactions(id),
    entry_date DATE NOT NULL,
    description TEXT,
    status VARCHAR(16) NOT NULL DEFAULT 'posted',
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    created_by UUID REFERENCES users(id),
    CONSTRAINT journal_status CHECK (status IN ('posted', 'reversed'))
);

CREATE TABLE journal_lines (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    journal_entry_id UUID NOT NULL REFERENCES journal_entries(id) ON DELETE CASCADE,
    account_id UUID NOT NULL REFERENCES accounts(id),
    debit_minor BIGINT NOT NULL DEFAULT 0,
    credit_minor BIGINT NOT NULL DEFAULT 0,
    memo TEXT,
    CONSTRAINT journal_line_one_side CHECK (
        (debit_minor > 0 AND credit_minor = 0)
        OR (credit_minor > 0 AND debit_minor = 0)
    )
);

CREATE TABLE payments (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    business_id UUID NOT NULL REFERENCES businesses(id),
    party_id UUID REFERENCES parties(id),
    payment_type VARCHAR(16) NOT NULL,
    payment_mode VARCHAR(16) NOT NULL,
    amount_minor BIGINT NOT NULL,
    payment_date DATE NOT NULL,
    reference VARCHAR(100),
    status VARCHAR(16) NOT NULL DEFAULT 'active',
    cancelled_at TIMESTAMPTZ,
    cancellation_reason TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    created_by UUID REFERENCES users(id),
    CONSTRAINT payments_type CHECK (payment_type IN ('payment_in', 'payment_out')),
    CONSTRAINT payments_mode CHECK (
        payment_mode IN ('cash', 'upi', 'card', 'bank', 'cheque')
    ),
    CONSTRAINT payments_status CHECK (status IN ('active', 'cancelled')),
    CONSTRAINT payments_positive CHECK (amount_minor > 0)
);

CREATE TABLE payment_allocations (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    payment_id UUID NOT NULL REFERENCES payments(id),
    transaction_id UUID NOT NULL REFERENCES transactions(id),
    amount_minor BIGINT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT payment_allocation_positive CHECK (amount_minor > 0),
    UNIQUE (payment_id, transaction_id)
);

CREATE TABLE party_ledger (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    business_id UUID NOT NULL REFERENCES businesses(id),
    party_id UUID NOT NULL REFERENCES parties(id),
    transaction_id UUID REFERENCES transactions(id),
    payment_id UUID REFERENCES payments(id),
    entry_type VARCHAR(32) NOT NULL,
    debit_minor BIGINT NOT NULL DEFAULT 0,
    credit_minor BIGINT NOT NULL DEFAULT 0,
    entry_date DATE NOT NULL,
    description TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT party_ledger_side CHECK (
        (debit_minor > 0 AND credit_minor = 0)
        OR (credit_minor > 0 AND debit_minor = 0)
    )
);

CREATE INDEX party_ledger_business_party_idx
    ON party_ledger (business_id, party_id, entry_date);
