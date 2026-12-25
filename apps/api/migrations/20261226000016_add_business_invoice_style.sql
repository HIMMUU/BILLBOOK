-- Per-business customizable invoice/quotation/summary design & template preferences
ALTER TABLE businesses
    ADD COLUMN IF NOT EXISTS invoice_style JSONB NOT NULL DEFAULT '{}'::jsonb;
