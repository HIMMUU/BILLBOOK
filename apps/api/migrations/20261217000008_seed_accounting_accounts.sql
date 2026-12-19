INSERT INTO accounts (business_id, code, name, account_type)
SELECT b.id, defaults.code, defaults.name, defaults.account_type
FROM businesses AS b
CROSS JOIN (
    VALUES
        ('1200', 'Inventory', 'asset'),
        ('1300', 'GST input credit', 'asset'),
        ('2000', 'Accounts payable', 'payable'),
        ('2200', 'Customer advances', 'liability'),
        ('2300', 'Supplier advances', 'asset'),
        ('5000', 'Purchases', 'expense')
) AS defaults(code, name, account_type)
ON CONFLICT (business_id, code) DO NOTHING;
