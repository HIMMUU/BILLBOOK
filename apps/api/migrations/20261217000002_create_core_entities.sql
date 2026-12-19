CREATE TABLE parties (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    business_id UUID NOT NULL REFERENCES businesses(id),
    name VARCHAR(200) NOT NULL,
    phone VARCHAR(20),
    email VARCHAR(320),
    gstin VARCHAR(15),
    party_type VARCHAR(16) NOT NULL DEFAULT 'customer',
    credit_limit_minor BIGINT NOT NULL DEFAULT 0,
    credit_period_days INTEGER NOT NULL DEFAULT 0,
    billing_address JSONB,
    shipping_address JSONB,
    notes TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    deleted_at TIMESTAMPTZ,
    CONSTRAINT parties_type CHECK (party_type IN ('customer', 'supplier', 'both'))
);

CREATE INDEX parties_business_name_idx ON parties (business_id, name);
CREATE INDEX parties_business_phone_idx ON parties (business_id, phone);

CREATE TABLE items (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    business_id UUID NOT NULL REFERENCES businesses(id),
    name VARCHAR(200) NOT NULL,
    item_code VARCHAR(100),
    barcode VARCHAR(100),
    hsn_sac VARCHAR(20),
    item_type VARCHAR(16) NOT NULL DEFAULT 'product',
    unit VARCHAR(32) NOT NULL DEFAULT 'pcs',
    sale_price_minor BIGINT NOT NULL DEFAULT 0,
    purchase_price_minor BIGINT NOT NULL DEFAULT 0,
    mrp_minor BIGINT NOT NULL DEFAULT 0,
    tax_rate_basis_points INTEGER NOT NULL DEFAULT 0,
    tax_inclusive BOOLEAN NOT NULL DEFAULT FALSE,
    low_stock_quantity NUMERIC(18, 3) NOT NULL DEFAULT 0,
    opening_stock NUMERIC(18, 3) NOT NULL DEFAULT 0,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    deleted_at TIMESTAMPTZ,
    CONSTRAINT items_type CHECK (item_type IN ('product', 'service')),
    CONSTRAINT items_prices_nonnegative CHECK (
        sale_price_minor >= 0 AND purchase_price_minor >= 0 AND mrp_minor >= 0
    )
);

CREATE UNIQUE INDEX items_business_code_unique
    ON items (business_id, item_code) WHERE item_code IS NOT NULL AND deleted_at IS NULL;
CREATE UNIQUE INDEX items_business_barcode_unique
    ON items (business_id, barcode) WHERE barcode IS NOT NULL AND deleted_at IS NULL;
CREATE INDEX items_business_search_idx
    ON items (business_id, name) WHERE deleted_at IS NULL;

CREATE TABLE number_series (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    business_id UUID NOT NULL REFERENCES businesses(id),
    document_type VARCHAR(32) NOT NULL,
    prefix VARCHAR(32) NOT NULL,
    financial_year VARCHAR(16) NOT NULL,
    next_number BIGINT NOT NULL DEFAULT 1,
    padding INTEGER NOT NULL DEFAULT 4,
    UNIQUE (business_id, document_type, financial_year)
);

CREATE TABLE transactions (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    business_id UUID NOT NULL REFERENCES businesses(id),
    party_id UUID REFERENCES parties(id),
    document_type VARCHAR(32) NOT NULL,
    document_number VARCHAR(64),
    status VARCHAR(16) NOT NULL DEFAULT 'draft',
    transaction_date DATE NOT NULL,
    due_date DATE,
    subtotal_minor BIGINT NOT NULL DEFAULT 0,
    discount_minor BIGINT NOT NULL DEFAULT 0,
    tax_minor BIGINT NOT NULL DEFAULT 0,
    round_off_minor BIGINT NOT NULL DEFAULT 0,
    grand_total_minor BIGINT NOT NULL DEFAULT 0,
    amount_paid_minor BIGINT NOT NULL DEFAULT 0,
    place_of_supply VARCHAR(2),
    notes TEXT,
    finalized_at TIMESTAMPTZ,
    cancelled_at TIMESTAMPTZ,
    cancellation_reason TEXT,
    created_by UUID REFERENCES users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT transactions_status CHECK (
        status IN ('draft', 'finalized', 'cancelled')
    )
);

CREATE UNIQUE INDEX transactions_business_document_unique
    ON transactions (business_id, document_type, document_number)
    WHERE document_number IS NOT NULL;
CREATE INDEX transactions_business_date_idx
    ON transactions (business_id, transaction_date DESC);

CREATE TABLE transaction_lines (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    transaction_id UUID NOT NULL REFERENCES transactions(id) ON DELETE CASCADE,
    item_id UUID NOT NULL REFERENCES items(id),
    description VARCHAR(300),
    quantity_minor BIGINT NOT NULL,
    unit VARCHAR(32) NOT NULL,
    unit_price_minor BIGINT NOT NULL,
    discount_minor BIGINT NOT NULL DEFAULT 0,
    tax_rate_basis_points INTEGER NOT NULL DEFAULT 0,
    tax_minor BIGINT NOT NULL DEFAULT 0,
    line_total_minor BIGINT NOT NULL,
    sort_order INTEGER NOT NULL DEFAULT 0,
    CONSTRAINT transaction_lines_quantity_positive CHECK (quantity_minor > 0)
);

CREATE TABLE tax_rules (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    business_id UUID REFERENCES businesses(id),
    hsn_sac VARCHAR(20),
    supply_type VARCHAR(16) NOT NULL,
    cgst_basis_points INTEGER NOT NULL DEFAULT 0,
    sgst_basis_points INTEGER NOT NULL DEFAULT 0,
    igst_basis_points INTEGER NOT NULL DEFAULT 0,
    cess_basis_points INTEGER NOT NULL DEFAULT 0,
    effective_from DATE NOT NULL,
    effective_to DATE,
    active BOOLEAN NOT NULL DEFAULT TRUE,
    CONSTRAINT tax_rules_supply_type CHECK (
        supply_type IN ('intra_state', 'inter_state', 'export', 'exempt')
    )
);

CREATE INDEX tax_rules_lookup_idx
    ON tax_rules (hsn_sac, effective_from, effective_to);
