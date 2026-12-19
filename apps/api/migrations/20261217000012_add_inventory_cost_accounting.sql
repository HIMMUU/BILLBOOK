ALTER TABLE transaction_lines
    ADD COLUMN unit_cost_minor BIGINT,
    ADD CONSTRAINT transaction_lines_unit_cost_nonnegative
        CHECK (unit_cost_minor IS NULL OR unit_cost_minor >= 0);

UPDATE transaction_lines AS tl
SET unit_cost_minor = tl.unit_price_minor
FROM transactions AS t
WHERE t.id = tl.transaction_id
  AND t.document_type = 'purchase';

ALTER TABLE sales_return_lines
    ADD COLUMN cost_minor BIGINT NOT NULL DEFAULT 0,
    ADD CONSTRAINT sales_return_lines_cost_nonnegative
        CHECK (cost_minor >= 0);

INSERT INTO accounts (business_id, code, name, account_type)
SELECT b.id, '6000', 'Cost of goods sold', 'expense'
FROM businesses AS b
ON CONFLICT (business_id, code) DO NOTHING;
