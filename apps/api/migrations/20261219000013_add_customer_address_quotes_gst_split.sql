-- Add contact_name to parties (billing_address JSONB already exists)
ALTER TABLE parties
    ADD COLUMN contact_name VARCHAR(200);

-- Add short summary description to items
ALTER TABLE items
    ADD COLUMN description TEXT;

-- Optional contact/address details on businesses for invoice/quotation PDFs
ALTER TABLE businesses
    ADD COLUMN phone VARCHAR(20),
    ADD COLUMN email VARCHAR(320),
    ADD COLUMN address JSONB;

-- Add GST component breakdown and quotation conversion link to transactions
ALTER TABLE transactions
    ADD COLUMN cgst_minor BIGINT NOT NULL DEFAULT 0,
    ADD COLUMN sgst_minor BIGINT NOT NULL DEFAULT 0,
    ADD COLUMN igst_minor BIGINT NOT NULL DEFAULT 0,
    ADD COLUMN cess_minor BIGINT NOT NULL DEFAULT 0,
    ADD COLUMN source_transaction_id UUID REFERENCES transactions(id);

ALTER TABLE transactions DROP CONSTRAINT transactions_status;
ALTER TABLE transactions
    ADD CONSTRAINT transactions_status CHECK (
        status IN ('draft', 'finalized', 'cancelled', 'converted')
    );

-- Support custom (non-catalog) lines, product snapshots, and GST split on transaction_lines
ALTER TABLE transaction_lines
    ALTER COLUMN item_id DROP NOT NULL,
    ADD COLUMN item_name VARCHAR(200),
    ADD COLUMN hsn_sac VARCHAR(20),
    ADD COLUMN cgst_minor BIGINT NOT NULL DEFAULT 0,
    ADD COLUMN sgst_minor BIGINT NOT NULL DEFAULT 0,
    ADD COLUMN igst_minor BIGINT NOT NULL DEFAULT 0,
    ADD COLUMN cess_minor BIGINT NOT NULL DEFAULT 0;

UPDATE transaction_lines AS tl
SET item_name = i.name,
    hsn_sac = i.hsn_sac
FROM items AS i
WHERE i.id = tl.item_id
  AND tl.item_name IS NULL;

-- Backfill CGST/SGST/IGST split on existing finalized transactions from stored tax_minor
UPDATE transactions AS t
SET cgst_minor = CASE
        WHEN t.place_of_supply IS NOT NULL
         AND b.state_code IS NOT NULL
         AND t.place_of_supply <> b.state_code
        THEN 0
        ELSE t.tax_minor / 2
    END,
    sgst_minor = CASE
        WHEN t.place_of_supply IS NOT NULL
         AND b.state_code IS NOT NULL
         AND t.place_of_supply <> b.state_code
        THEN 0
        ELSE t.tax_minor - (t.tax_minor / 2)
    END,
    igst_minor = CASE
        WHEN t.place_of_supply IS NOT NULL
         AND b.state_code IS NOT NULL
         AND t.place_of_supply <> b.state_code
        THEN t.tax_minor
        ELSE 0
    END
FROM businesses AS b
WHERE b.id = t.business_id
  AND t.tax_minor > 0;

UPDATE transaction_lines AS tl
SET cgst_minor = CASE
        WHEN t.igst_minor > 0 THEN 0
        ELSE tl.tax_minor / 2
    END,
    sgst_minor = CASE
        WHEN t.igst_minor > 0 THEN 0
        ELSE tl.tax_minor - (tl.tax_minor / 2)
    END,
    igst_minor = CASE
        WHEN t.igst_minor > 0 THEN tl.tax_minor
        ELSE 0
    END
FROM transactions AS t
WHERE t.id = tl.transaction_id
  AND tl.tax_minor > 0;

-- Add GST split columns to return line tables
ALTER TABLE sales_return_lines
    ADD COLUMN cgst_minor BIGINT NOT NULL DEFAULT 0,
    ADD COLUMN sgst_minor BIGINT NOT NULL DEFAULT 0,
    ADD COLUMN igst_minor BIGINT NOT NULL DEFAULT 0;

ALTER TABLE purchase_return_lines
    ADD COLUMN cgst_minor BIGINT NOT NULL DEFAULT 0,
    ADD COLUMN sgst_minor BIGINT NOT NULL DEFAULT 0,
    ADD COLUMN igst_minor BIGINT NOT NULL DEFAULT 0;

CREATE INDEX transactions_source_idx
    ON transactions (source_transaction_id)
    WHERE source_transaction_id IS NOT NULL;
