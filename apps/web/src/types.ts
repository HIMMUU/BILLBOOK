export type Business = {
  id: string
  name: string
  gstin: string | null
  pan: string | null
  state_code: string | null
}

export type BusinessMembership = Business & {
  role: string
}

export type Party = {
  id: string
  name: string
  phone: string | null
  email: string | null
  gstin: string | null
  party_type: string
  credit_limit_minor: number
  credit_period_days: number
  notes: string | null
}

export type PartyLedgerEntry = {
  id: string
  entry_date: string
  entry_type: string
  description: string | null
  debit_minor: number
  credit_minor: number
  balance_minor: number
}

export type Item = {
  id: string
  name: string
  item_code: string | null
  barcode: string | null
  hsn_sac: string | null
  item_type: string
  unit: string
  sale_price_minor: number
  purchase_price_minor: number
  mrp_minor: number
  tax_rate_basis_points: number
  low_stock_quantity_minor: number
}

export type Account = {
  id: string
  code: string
  name: string
  account_type: string
}

export type StockSummary = {
  item_id: string
  name: string
  item_code: string | null
  unit: string
  on_hand_quantity_minor: number
  low_stock_quantity_minor: number
  is_low_stock: boolean
}

export type AuthResponse = {
  access_token: string
  refresh_token: string
  expires_in: number
}

export type Transaction = {
  id: string
  party_id: string | null
  document_type: string
  document_number: string | null
  transaction_date: string
  party_name: string | null
  grand_total_minor: number
  amount_paid_minor: number
  amount_returned_minor: number
  status: string
  payment_status: string
}

export type PaymentResponse = {
  id: string
  amount_minor: number
  payment_type: string
  payment_mode: string
  allocated_minor: number
  unallocated_minor: number
}

export type PaymentSummary = {
  id: string
  party_id: string | null
  party_name: string | null
  payment_type: string
  payment_mode: string
  amount_minor: number
  allocated_minor: number
  unallocated_minor: number
  payment_date: string
  reference: string | null
  status: string
}

export type Invoice = {
  id: string
  document_number: string | null
  status: string
  subtotal_minor: number
  tax_minor: number
  grand_total_minor: number
}

export type ReturnableLine = {
  source_line_id: string
  item_id: string
  item_name: string
  source_quantity_minor: number
  returned_quantity_minor: number
  remaining_quantity_minor: number
  unit: string
  unit_price_minor: number
  tax_rate_basis_points: number
  source_discount_minor: number
  returned_discount_minor: number
  source_subtotal_minor: number
  returned_subtotal_minor: number
  source_tax_minor: number
  returned_tax_minor: number
  source_total_minor: number
  returned_total_minor: number
}

export type Expense = {
  id: string
  account_id: string
  account_name: string
  amount_minor: number
  expense_date: string
  payment_mode: string
  description: string
}

export type ReportSummary = {
  sales_today_minor: number
  sales_month_minor: number
  purchases_month_minor: number
  expenses_month_minor: number
  receivables_minor: number
  payables_minor: number
  output_tax_month_minor: number
  input_tax_month_minor: number
  low_stock_items: number
}

export type TrialBalanceRow = {
  account_id: string
  code: string
  name: string
  account_type: string
  debit_minor: number
  credit_minor: number
  balance_minor: number
}

export type StatementLine = {
  code: string
  name: string
  balance_minor: number
}

export type FinancialStatements = {
  from: string
  to: string
  as_of: string
  income: StatementLine[]
  expenses: StatementLine[]
  total_income_minor: number
  total_expenses_minor: number
  net_profit_minor: number
  assets: StatementLine[]
  liabilities: StatementLine[]
  equity: StatementLine[]
  retained_earnings_minor: number
  total_assets_minor: number
  total_liabilities_minor: number
  total_equity_minor: number
  balance_difference_minor: number
  uncosted_invoice_count: number
  uncosted_invoice_count_as_of: number
}

export type AppTab =
  | 'dashboard'
  | 'parties'
  | 'items'
  | 'inventory'
  | 'sales'
  | 'purchases'
  | 'returns'
  | 'sales-returns'
  | 'expenses'
  | 'reports'
  | 'transactions'
  | 'payments'
