CREATE TABLE sales_returns (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    business_id UUID NOT NULL REFERENCES businesses(id),
    invoice_transaction_id UUID NOT NULL REFERENCES transactions(id),
    return_transaction_id UUID NOT NULL UNIQUE REFERENCES transactions(id),
    amount_minor BIGINT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT sales_returns_positive CHECK (amount_minor > 0),
    UNIQUE (id, business_id)
);

CREATE INDEX sales_returns_invoice_idx
    ON sales_returns (invoice_transaction_id);

CREATE TABLE sales_return_lines (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    sales_return_id UUID NOT NULL REFERENCES sales_returns(id),
    source_line_id UUID NOT NULL REFERENCES transaction_lines(id),
    item_id UUID NOT NULL REFERENCES items(id),
    quantity_minor BIGINT NOT NULL,
    subtotal_minor BIGINT NOT NULL,
    discount_minor BIGINT NOT NULL DEFAULT 0,
    tax_minor BIGINT NOT NULL DEFAULT 0,
    total_minor BIGINT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT sales_return_lines_positive CHECK (
        quantity_minor > 0 AND subtotal_minor >= 0 AND discount_minor >= 0
        AND tax_minor >= 0 AND total_minor >= 0
    ),
    CONSTRAINT sales_return_lines_total_matches
        CHECK (total_minor = subtotal_minor + tax_minor),
    UNIQUE (sales_return_id, source_line_id)
);

CREATE INDEX sales_return_lines_source_idx
    ON sales_return_lines (source_line_id);
