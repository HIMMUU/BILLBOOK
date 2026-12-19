# BillBook — PRD vs. Current Implementation Verification

**Verified on:** 2026-12-19 against `apps/api/migrations/*`, `apps/api/src/main.rs`, and `apps/web/src/App.tsx`.

**Legend:**
- `[DONE]` Implemented end-to-end (DB + API + Web UI where applicable)
- `[PARTIAL]` Implemented partially or simplified compared to PRD
- `[SCHEMA ONLY]` DB table/columns exist in migrations, not wired in API/UI
- `[MISSING]` Not yet implemented

---

## Architecture & Global Non-Functional Principles (PRD Sections 3 & 5)

| Principle / NFR | Status | Current Reality in Repo |
|---|---|---|
| Multi-tenant (`business_id` everywhere) | `[PARTIAL]` | Query-layer isolation via `X-Business-ID` + `memberships` check on every endpoint; **Postgres RLS not enabled**. |
| Integer minor units (never floats) | `[DONE]` | Money in `BIGINT` paise (`*_minor`), qty in thousandths, tax in basis points. |
| Immutable finalized invoices + controlled edit/cancel | `[PARTIAL]` | Finalized invoices cannot be edited/deleted, **but draft, edit, and cancel flows are missing**. |
| Audit log (`who, when, before/after`) | `[DONE]` | `write_audit_log` writes `actor_user_id`, `action`, `before_data`, `after_data`, `idempotency_key` into `audit_log` on business, party, item, invoice, purchase, return, payment, and expense mutations; `created_by` is populated on transactions/stock/payments/journals. |
| Soft delete transactions / hard delete drafts | `[MISSING]` | No draft/delete/cancel endpoints for transactions. |
| Idempotency keys on all create endpoints | `[PARTIAL]` | Enforced on all 6 financial write endpoints (`invoices/finalize`, `purchases/finalize`, `purchases/returns`, `invoices/returns`, `payments`, `expenses`); **not** on `parties`, `items`, `businesses`. |
| OpenAPI / API docs | `[DONE]` | `utoipa` OpenAPI JSON (`/openapi.json`) + Swagger UI (`/docs`). |
| Automated tests (95%+ tax/ledger, 70%+ overall) | `[PARTIAL]` | **9 Rust unit tests** (`calculate_invoice_line`, `proportional_return_amount`, `validate_gstin`, `validate_pan`, `indian_financial_year`, `payment_account_code`). Zero DB integration tests, zero frontend E2E tests yet. |

---

## Phase 1: Foundation, Auth and Business Setup

| PRD Requirement | Status | Details / Gaps |
|---|---|---|
| Mobile number + OTP login (5 min expiry, 5 attempts, rate limit) | `[MISSING]` | Schema has `users.mobile`, but API only supports email + password (`/auth/signup`, `/auth/login`). |
| Email + password + JWT access + refresh rotation | `[DONE]` | Argon2 password hashing, 15m JWT access tokens, 30d SHA-256 refresh tokens with rotation & revocation (`refresh_sessions`), plus `POST /api/v1/auth/logout` and Sign Out in UI. |
| Business creation (name, logo, address, phone, email, GSTIN, PAN, state, type, FY start) | `[PARTIAL]` | `GET /api/v1/businesses` (list + role + UI switcher) and `POST /api/v1/businesses` (`name`, `gstin`, `pan`, `state_code`) work. Missing logo, address, phone, email, business type, FY start month input, and business update/settings. |
| GSTIN format validation + state code derivation | `[DONE]` | `validate_gstin` enforces 15-char Indian GSTIN regex + Mod-36 check digit and derives 2-digit `state_code` (and PAN if omitted). |
| RBAC (Owner, Admin, Salesperson, Accountant, Viewer) | `[PARTIAL]` | Enforced on API endpoints via `verified_writer_business_id`. Missing member invitation, member listing, role management UI/API, and granular permission matrix (`see-profit`, `export`, etc.). |
| Configurable number series per doc type & FY | `[PARTIAL]` | Concurrency-safe DB counter in `number_series` (`INV`, `PUR`, `PR`, `CN` per Apr–Mar FY), **but** prefix/padding/reset UI & config endpoints are missing. |
| Settings (currency, date format, Hindi/EN i18n, tax mode) | `[MISSING]` | Hardcoded INR, `en-IN` formatting, English-only UI, exclusive tax only. |
| Audit log service | `[DONE]` | `helpers::write_audit_log` persists audit entries inside DB transactions across all mutations. |
| CI/CD, environments, seed data | `[MISSING]` | Local `docker-compose.yml` + Neon config exist; no CI/CD workflows (`.github/workflows`), no seed script beyond default chart of accounts. |

---

## Phase 2: Party and Item Masters

| PRD Requirement | Status | Details / Gaps |
|---|---|---|
| Party CRUD (customer/supplier/both, phone, email, GSTIN) | `[PARTIAL]` | `GET/POST /api/v1/parties` + `PUT /api/v1/parties/{id}` + `?q=` search work (exposes `gstin`, `credit_limit_minor`, `credit_period_days`, `notes`). **Missing:** soft-delete, opening balance, billing/shipping addresses, grouping/tags, custom fields. |
| Party balance computed from ledger + running statement | `[DONE]` | `GET /api/v1/parties/{party_id}/ledger` computes running `balance_minor` via SQL window function (`SUM(debit - credit)`). Missing opening balance entry flow. |
| Item CRUD (name, code, barcode, HSN/SAC, unit, prices, tax rate, low stock) | `[PARTIAL]` | `GET/POST /api/v1/items` + `PUT /api/v1/items/{id}` + `?q=` search work; UI exposes name, item code, HSN/SAC, unit, sale/purchase price, GST %, low-stock level. **Missing:** soft-delete, barcode input in UI, secondary unit + conversion, tax-inclusive flag, discount defaults, opening stock, categories, images, party price lists. |
| Fast search (trigram / FTS <300ms for 50k items) | `[PARTIAL]` | `?q=` `ILIKE` search works on `/parties` and `/items`, but pagination and `pg_trgm` GIN indexes are not added yet. |
| Bulk import/export + duplicate detection | `[MISSING]` | DB has partial unique indexes on `item_code` and `barcode`, no GSTIN/phone duplicate check or CSV/Excel import/export. |

---

## Phase 3: Core Sales Invoicing

| PRD Requirement | Status | Details / Gaps |
|---|---|---|
| Create & finalize sales invoice (walk-in or party, multi-line, qty, tax, paid now) | `[PARTIAL]` | `POST /api/v1/invoices/finalize` atomically assigns doc number, writes `transactions`, `transaction_lines`, `stock_ledger`, `journal_entries`, `payments`, `payment_allocations`, `party_ledger`, and `audit_log`. UI supports customer, multi-line qty, line discount, paid now, and `payment_mode` (routing cash to `1000`, non-cash to `1010`). **Remaining UI/API gaps:** due date, place of supply selector, notes/terms, additional charges, round-off, barcode/search picker. |
| Automatic intra-state (CGST+SGST) vs inter-state (IGST) + cess + inclusive pricing | `[MISSING]` | Tax is a single aggregate percentage (`tax_rate_basis_points`), exclusive only. No CGST/SGST/IGST/Cess split or place-of-supply tax logic. |
| Rounding rules & round-off line | `[SCHEMA ONLY]` | `transactions.round_off_minor` column exists; not computed or exposed. |
| Stock-out policy (block, warn, allow negative) | `[MISSING]` | Allows negative stock silently (flagged only as `is_low_stock` on Inventory/Summary). |
| Invoice templates (A4, A5, thermal 2"/3", compact), UPI QR, signature, amount in words | `[PARTIAL]` | `Sales` screen shows a basic HTML receipt + `window.print()`. Missing templates, logo, signature, UPI QR, bank details, amount in words, PDF generation, WhatsApp/SMS/email sharing. |
| Draft / Finalized / Cancelled / Deleted + post-finalization edit with reversal | `[MISSING]` | All invoices are created directly as `finalized`. No draft, edit, or cancel endpoints. |
| Quick-bill POS mode | `[MISSING]` | Not built yet. |
| Transaction list with filters, search, totals | `[PARTIAL]` | `GET /api/v1/transactions` returns latest 100 transactions with derived `payment_status` and supports `?q=`, `?document_type=`, `?payment_status=` filters in API + UI; no pagination or drill-down detail view yet. |

---

## Phase 4: Purchases, Payments and Complete Transaction Suite

| PRD Requirement | Status | Details / Gaps |
|---|---|---|
| Purchase bill (`POST /api/v1/purchases/finalize`) | `[DONE]` | Atomic purchase bill, stock receipt, input GST (`1300`), payable (`2000`), optional upfront cash payment (`1000`). (Same UI gaps: no discount/due date/payment mode choice). |
| Purchase return / Debit note | `[DONE]` | `GET /api/v1/purchases/{id}/returnable-lines` + `POST /api/v1/purchases/returns` with proportional rounding (`proportional_return_amount`), stock reversal, supplier debit, and input GST reversal. |
| Sales return / Credit note | `[DONE]` | `GET /api/v1/invoices/{id}/returnable-lines` + `POST /api/v1/invoices/returns` for customer-linked invoices; restores stock, reverses output GST/sales/COGS, reduces receivable. |
| Payment-in & Payment-out with allocations & advances | `[PARTIAL]` | `GET/POST /api/v1/payments` supports `payment_in` & `payment_out`, multi-allocation in API, customer & supplier unallocated advances (`2200`/`2300`), and all modes (`cash` -> `1000`, `upi`/`card`/`bank`/`cheque` -> `1010`). **Remaining gaps:** multi-invoice auto-allocation in UI; cancel payment endpoint. |
| Expenses | `[PARTIAL]` | `GET/POST /api/v1/expenses` posts to expense accounts (`5100`–`5500`) and credits `1000` (cash) or `1010` (bank/upi/card/cheque). Missing custom expense categories, GST on expenses, recurring expenses, bill attachments. |
| Quotation, Sales Order, Proforma, Delivery Challan, Purchase Order, GRN + conversions | `[MISSING]` | None implemented. |
| Other income, recurring invoices, document linking | `[MISSING]` | None implemented. |

---

## Phase 5: Inventory and Stock Management

| PRD Requirement | Status | Details / Gaps |
|---|---|---|
| Stock ledger + derived on-hand stock + low-stock alerts | `[PARTIAL]` | `stock_ledger` records `sale`, `purchase`, `purchase_return`, `sales_return`. `GET /api/v1/inventory` derives on-hand and `is_low_stock`. Missing item-wise stock ledger view in UI and reorder suggestions. |
| Valuation methods (Weighted Average / FIFO) | `[MISSING]` | Currently uses item `purchase_price_minor` snapshot on sales (`unit_cost_minor`), not weighted-average or FIFO. |
| Batch & expiry tracking + FEFO | `[SCHEMA ONLY]` | `stock_ledger.batch_id` column exists; no `batches` table, API, or UI. |
| Serial / IMEI tracking | `[SCHEMA ONLY]` | `stock_ledger.serial_number` column exists; no validation/API/UI. |
| Multi-godown & stock transfers | `[SCHEMA ONLY]` | `stock_ledger.godown_id` column exists; no `godowns` table, API, or UI. |
| Stock adjustments (damage/loss/found) | `[MISSING]` | No endpoint or UI. |
| Stock reports (valuation, dead stock, batch/expiry, godown) & barcode tools | `[MISSING]` | Only basic current stock summary exists. |

---

## Phase 6: Accounting, Banking and Business Reports

| PRD Requirement | Status | Details / Gaps |
|---|---|---|
| Double-entry ledger + Chart of accounts | `[DONE]` | Auto-seeded 17-account COA + DB-enforced balanced journal triggers (`05`, `07`). Missing custom account creation UI/API. |
| Dashboard metrics | `[PARTIAL]` | `GET /api/v1/reports/summary` returns today's sales, month sales/purchases/expenses, receivables, payables, output/input tax, low-stock count. Dashboard UI shows 3 cards (`Today's sales`, `Receivables`, `Low stock`); Reports UI shows the rest. Missing charts, cash/bank balance cards, top items/parties. |
| Trial balance | `[DONE]` | `GET /api/v1/reports/trial-balance` reads directly from posted `journal_lines`. |
| Profit & Loss + Balance Sheet | `[DONE]` | `GET /api/v1/reports/financial-statements?from=&to=&as_of=` computes P&L, Balance Sheet, retained earnings, balance check, and `uncosted_invoice_count` warnings. |
| Cash & Bank accounts, deposits/withdrawals/transfers, Cheques, Loans, Bank recon | `[MISSING]` | Only seeded `1000` Cash and `1010` Bank exist; no multi-bank management, transfers, cheques, loans, or CSV statement import. |
| Day book, Party outstanding ageing (0-30/31-60/61-90/90+), Item/Party profit, Cash flow | `[MISSING]` | Not implemented. |
| FY close, carry-forward & period locking | `[MISSING]` | Not implemented. |
| Report export (PDF, Excel, CSV) | `[PARTIAL]` | Only GST registers export as CSV; no PDF/Excel export for P&L, Balance Sheet, Trial Balance, or Party Statements. |

---

## Phase 7: GST and Statutory Compliance

| PRD Requirement | Status | Details / Gaps |
|---|---|---|
| Configurable dated tax rules (`tax_rules`) | `[SCHEMA ONLY]` | `tax_rules` table exists in migration `02`; unused in API. |
| GST register exports | `[PARTIAL]` | `GET /api/v1/reports/gst-register.csv` exports sales/purchase registers with returns as negative lines, **aggregate tax only** (no CGST/SGST/IGST/Cess split). |
| GSTR-1 (B2B/B2CL/B2CS/CDNR/HSN/JSON) & GSTR-3B | `[MISSING]` | Not implemented. |
| E-Invoicing (IRN/QR via GSP/IRP) & E-Way Bill | `[MISSING]` | Not implemented. |
| GSTR-2B reconciliation, TDS/TCS, Composition, RCM/SEZ/Exports | `[MISSING]` | Not implemented. |

---

## Phase 8: Mobile App, Offline-First Sync, POS and Printing

| PRD Requirement | Status | Details / Gaps |
|---|---|---|
| PWA shell | `[PARTIAL]` | `vite-plugin-pwa` precaches static assets (`sw.js`, manifest) and shows offline warning banner. **Explicitly does not queue financial operations offline.** |
| React Native Android/iOS app + local SQLite (WatermelonDB) + sync engine | `[MISSING]` | No mobile app or sync protocol/cursor/tombstones. |
| POS mode, Bluetooth/USB ESC/POS thermal printing, barcode camera scan, i18n (Hindi+) | `[MISSING]` | Only browser `window.print()` on Sales receipt. |

---

## Phase 9 & Phase 10: Growth, Collaboration, Security Hardening, Monetization, Launch

| PRD Requirement | Status | Details / Gaps |
|---|---|---|
| WhatsApp/SMS reminders, UPI QR/Razorpay links, Online store link, CA access, Loyalty, Backups, Public API, Desktop Electron/PWA | `[MISSING]` | None implemented. |
| Security hardening, RLS, field encryption, DPDP export/delete, Load tests, Subscription/billing, Analytics | `[MISSING]` | Basic CORS, 1 MiB body limit, Argon2, JWT secret length check, and Swagger UI exist; rest pending. |
