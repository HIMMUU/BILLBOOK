INSERT INTO accounts (business_id, code, name, account_type)
SELECT b.id, defaults.code, defaults.name, defaults.account_type
FROM businesses AS b
CROSS JOIN (
    VALUES
        ('1000', 'Cash in hand', 'cash'),
        ('1100', 'Accounts receivable', 'receivable'),
        ('2100', 'GST payable', 'liability'),
        ('4000', 'Sales', 'income')
) AS defaults(code, name, account_type)
ON CONFLICT (business_id, code) DO NOTHING;
