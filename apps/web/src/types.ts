export type Address = {
  line1: string
  line2: string | null
  state: string
  state_code: string | null
  pincode: string
}

export type InvoiceTemplateId =
  | 'classic_emerald'
  | 'modern_minimal'
  | 'executive_navy'
  | 'bold_banner'
  | 'royal_bordered'
  | 'accent_sidebar'
  | 'warm_editorial'
  | 'tech_mono'
  | 'compact_gst'
  | 'gradient_card'

export type InvoiceStyle = {
  template_id: InvoiceTemplateId
  primary_color: string
  accent_color: string
  font_family: 'helvetica' | 'times' | 'courier'
  font_scale: number
  logo_size: 'sm' | 'md' | 'lg'
  show_logo: boolean
  show_bank_details: boolean
  show_stamp: boolean
  show_terms: boolean
  show_amount_in_words: boolean
  show_payment_history: boolean
  compact_rows: boolean
  footer_note: string | null
}

export type Business = {
  id: string
  name: string
  gstin: string | null
  pan: string | null
  state_code: string | null
  phone: string | null
  email: string | null
  address: Address | null
  logo_data_url: string | null
  stamp_signature_data_url: string | null
  bank_account_name: string | null
  bank_name: string | null
  bank_account_number: string | null
  bank_ifsc: string | null
  bank_branch: string | null
  terms_and_conditions: string | null
  invoice_style: InvoiceStyle
}

export type BusinessMembership = Omit<Business, 'logo_data_url' | 'stamp_signature_data_url'> & {
  has_logo: boolean
  has_stamp_signature: boolean
  role: string
}

export type Party = {
  id: string
  name: string
  contact_name: string | null
  phone: string | null
  email: string | null
  gstin: string | null
  party_type: string
  billing_address: Address | null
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
  description: string | null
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
  subtotal_minor: number
  cgst_minor: number
  sgst_minor: number
  igst_minor: number
  tax_minor: number
  grand_total_minor: number
  amount_paid_minor: number
  amount_returned_minor: number
  status: string
  payment_status: string
  source_transaction_id: string | null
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
  cgst_minor: number
  sgst_minor: number
  igst_minor: number
  tax_minor: number
  grand_total_minor: number
}

export type DocumentLineDetail = {
  id: string
  item_id: string | null
  item_name: string
  description: string | null
  hsn_sac: string | null
  quantity_minor: number
  unit: string
  unit_price_minor: number
  discount_minor: number
  taxable_minor: number
  tax_rate_basis_points: number
  cgst_minor: number
  sgst_minor: number
  igst_minor: number
  tax_minor: number
  line_total_minor: number
}

export type DocumentDetail = {
  id: string
  party_id: string | null
  document_type: string
  document_number: string | null
  status: string
  payment_status: string
  transaction_date: string
  due_date: string | null
  place_of_supply: string | null
  subtotal_minor: number
  discount_minor: number
  cgst_minor: number
  sgst_minor: number
  igst_minor: number
  tax_minor: number
  grand_total_minor: number
  amount_paid_minor: number
  amount_returned_minor: number
  notes: string | null
  lines: DocumentLineDetail[]
}

export type ReturnableLine = {
  source_line_id: string
  item_id: string | null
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

export type SalesSummaryEntry = {
  sequence: number
  id: string
  customer_name: string
  invoice_date: string
  invoice_number: string
  amount_minor: number
  cgst_minor: number
  igst_minor: number
  sgst_minor: number
  total_minor: number
  paid_minor: number
  balance_minor: number
  payment_status: string
}

export type SalesSummaryReport = {
  title: string
  period_label: string
  rows: SalesSummaryEntry[]
  total_amount_minor: number
  total_cgst_minor: number
  total_igst_minor: number
  total_sgst_minor: number
  total_grand_minor: number
  total_paid_minor: number
  total_balance_minor: number
}

export type AppTab =
  | 'dashboard'
  | 'parties'
  | 'items'
  | 'inventory'
  | 'quotations'
  | 'sales'
  | 'purchases'
  | 'returns'
  | 'sales-returns'
  | 'expenses'
  | 'reports'
  | 'transactions'
  | 'payments'
  | 'design'
