ALTER TABLE transactions
    ADD COLUMN amount_returned_minor BIGINT NOT NULL DEFAULT 0,
    ADD CONSTRAINT transactions_amount_returned_nonnegative
        CHECK (amount_returned_minor >= 0),
    ADD CONSTRAINT transactions_amount_returned_lte_total
        CHECK (amount_returned_minor <= grand_total_minor);

CREATE TABLE purchase_returns (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    business_id UUID NOT NULL REFERENCES businesses(id),
    purchase_transaction_id UUID NOT NULL REFERENCES transactions(id),
    return_transaction_id UUID NOT NULL UNIQUE REFERENCES transactions(id),
    amount_minor BIGINT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT purchase_returns_positive CHECK (amount_minor > 0),
    UNIQUE (id, business_id)
);

CREATE INDEX purchase_returns_purchase_idx
    ON purchase_returns (purchase_transaction_id);

CREATE TABLE purchase_return_lines (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    purchase_return_id UUID NOT NULL REFERENCES purchase_returns(id),
    source_line_id UUID NOT NULL REFERENCES transaction_lines(id),
    item_id UUID NOT NULL REFERENCES items(id),
    quantity_minor BIGINT NOT NULL,
    subtotal_minor BIGINT NOT NULL,
    discount_minor BIGINT NOT NULL DEFAULT 0,
    tax_minor BIGINT NOT NULL DEFAULT 0,
    total_minor BIGINT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT purchase_return_lines_positive CHECK (
        quantity_minor > 0 AND subtotal_minor >= 0 AND discount_minor >= 0
        AND tax_minor >= 0 AND total_minor >= 0
    ),
    CONSTRAINT purchase_return_lines_total_matches
        CHECK (total_minor = subtotal_minor + tax_minor),
    UNIQUE (purchase_return_id, source_line_id)
);

CREATE INDEX purchase_return_lines_source_idx
    ON purchase_return_lines (source_line_id);
