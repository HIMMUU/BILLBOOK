-- Tenant/business branding, bank account details, IFSC, terms & conditions, and stamp/signature
ALTER TABLE businesses
    ADD COLUMN logo_data_url TEXT,
    ADD COLUMN stamp_signature_data_url TEXT,
    ADD COLUMN bank_account_name VARCHAR(200),
    ADD COLUMN bank_name VARCHAR(200),
    ADD COLUMN bank_account_number VARCHAR(64),
    ADD COLUMN bank_ifsc VARCHAR(20),
    ADD COLUMN bank_branch VARCHAR(200),
    ADD COLUMN terms_and_conditions TEXT;
