INSERT INTO accounts (business_id, code, name, account_type)
SELECT b.id, defaults.code, defaults.name, defaults.account_type
FROM businesses AS b
CROSS JOIN (
    VALUES
        ('1010', 'Bank account', 'bank'),
        ('5100', 'Rent', 'expense'),
        ('5200', 'Salaries', 'expense'),
        ('5300', 'Utilities', 'expense'),
        ('5400', 'Transport', 'expense'),
        ('5500', 'Other expenses', 'expense')
) AS defaults(code, name, account_type)
ON CONFLICT (business_id, code) DO NOTHING;

CREATE TABLE expenses (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    business_id UUID NOT NULL REFERENCES businesses(id),
    account_id UUID NOT NULL REFERENCES accounts(id),
    journal_entry_id UUID NOT NULL UNIQUE REFERENCES journal_entries(id),
    amount_minor BIGINT NOT NULL,
    expense_date DATE NOT NULL,
    payment_mode VARCHAR(16) NOT NULL,
    description VARCHAR(500) NOT NULL,
    reference VARCHAR(100),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT expenses_positive CHECK (amount_minor > 0),
    CONSTRAINT expenses_mode CHECK (
        payment_mode IN ('cash', 'upi', 'card', 'bank', 'cheque')
    )
);

CREATE INDEX expenses_business_date_idx
    ON expenses (business_id, expense_date DESC);
