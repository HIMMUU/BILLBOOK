# BillBook — Continuation & Handoff Roadmap

This document tells the next AI/developer **what to build next and in what order** to advance BillBook toward the PRD MVP (Phases 1–4 + GST summaries + offline/print readiness) without breaking existing accounting guarantees.

---

## Priority 0: Immediate Foundations & Bug/Gap Fixes (Before Adding More Features)

1. **Commit current baseline to git** (`BILLBOOK/` currently has all app code untracked on `main`).
2. **Modularize `apps/api/src/main.rs` (4,767 lines) & `apps/web/src/App.tsx` (1,361 lines):**
   - Split Rust backend into modules: `config`, `db`, `auth`, `businesses`, `parties`, `items`, `inventory`, `invoices`, `purchases`, `returns`, `payments`, `expenses`, `reports`, `accounting` (tax + journal helpers).
   - Split React frontend into `src/lib/api.ts`, `src/types/`, `src/components/`, `src/pages/`, and wire `@tanstack/react-router` (already in `apps/web/package.json`).
3. **Fix Business Listing & Switching (`GET /api/v1/businesses`):**
   - Add `GET /api/v1/businesses` returning all businesses where the user has an active membership (`role` included).
   - Auto-select on login in `apps/web`, add a business switcher in the header, and add a **Sign out** button (plus `POST /api/v1/auth/logout` revoking the refresh session).
4. **Fix Payment Mode Cash vs. Bank Accounting Consistency:**
   - Currently `create_payment`, `finalize_invoice`, and `finalize_purchase` post all receipts/payments to `1000` (Cash in hand) even when `payment_mode` is `upi`, `bank`, `card`, or `cheque`.
   - Align with `create_expense`: route `"cash"` -> `1000` and `"upi" | "card" | "bank" | "cheque"` -> `1010` (or explicit `bank_account_id` later), and allow choosing `payment_mode` in `Sales` and `Purchases` UI.
5. **Add Integration Tests Against Real PostgreSQL:**
   - Add Rust integration tests (`tests/` or `#[sqlx::test]`) covering: tenant isolation (403 across businesses), RBAC role matrix, concurrent invoice numbering (50 parallel creates -> zero duplicates), idempotency replay/conflict, invoice->return->payment->trial-balance reconciliation.

---

## Priority 1: Complete MVP Core (Close Phases 1–4 Gaps)

1. **Audit Log & Actor Tracking (Phase 1 / Architecture):**
   - Populate `created_by` in `transactions`, `payments`, `journal_entries`, `stock_ledger` and `actor_user_id` in `idempotency_records`.
   - Add an `audit_log` writer helper called inside every financial/master mutation (`before_data`, `after_data`, `idempotency_key`).
2. **Real GST Split (CGST / SGST / IGST / Cess) & Tax Engine (Phase 3 & 7):**
   - Add `cgst_minor`, `sgst_minor`, `igst_minor`, `cess_minor` on `transaction_lines` and `transactions` (and return lines).
   - Use `businesses.state_code` vs `place_of_supply` (defaulting from party state/GSTIN) to split tax into CGST+SGST (intra-state) vs IGST (inter-state).
   - Seed/wire `tax_rules` and split `2100` GST payable / `1300` GST input credit (or sub-accounts for CGST/SGST/IGST) so GSTR-1 / GSTR-3B summaries become accurate.
   - Add GSTIN regex + checksum validation and state-code auto-derivation (`01`–`38`).
3. **Complete Party & Item Masters (Phase 2):**
   - Expose `PUT/DELETE` (soft-delete) for parties & items.
   - Expose existing DB columns in API + UI:
     - Parties: `gstin`, `credit_limit_minor`, `credit_period_days`, `billing_address`, `shipping_address`, `notes`, plus **opening balance** (posted via `party_ledger` + opening journal).
     - Items: `item_code`, `barcode`, `hsn_sac`, `item_type` (`product`/`service`), `unit`, `mrp_minor`, `tax_inclusive`, `opening_stock` (posted to `stock_ledger`).
   - Add search (`pg_trgm` / indexed `ILIKE`) and pagination on `/parties`, `/items`, `/transactions`.
4. **Complete Sales & Purchase Flows (Phase 3 & 4):**
   - Invoice drafts (`status = 'draft'`), cancel invoice (`status = 'cancelled'` with stock/ledger/journal reversal + audit log), line-level & bill-level discounts, due date, round-off (`round_off_minor`), additional charges, and configurable stock-out policy (`block` / `warn` / `allow`).
   - Invoice detail view + printable A4 & 3-inch thermal layout + UPI QR (`upi://pay?...`) + amount in words.
   - Quotations / Estimates / Sales Orders / Delivery Challans / Purchase Orders with conversion to Invoice/Purchase.
   - Payment listing, cancel payment (re-opens allocations), multi-invoice auto-allocation (oldest-first) in UI, and customer advance payments in UI.
5. **User/Role Administration & Business Settings (Phase 1):**
   - Endpoints & UI to update business profile, configure number series (`prefix`, `padding`), invite staff / assign roles (`owner`, `admin`, `salesperson`, `accountant`, `viewer`), and switch language (English / Hindi i18n).
   - Mobile + OTP auth flow (with rate-limiting and 5-min/5-attempt rules).

---

## Priority 2: Inventory Depth, Banking & GST Filing Reports (Phases 5–7)

1. **Phase 5 — Inventory:** Weighted-average (and optional FIFO) costing engine replacing the `purchase_price_minor` snapshot; stock adjustments (`damage`/`loss`/`found`); item-wise stock ledger UI; batch/expiry & serial/IMEI UI; multi-godown & stock transfers; CSV/Excel bulk import/export.
2. **Phase 6 — Accounting & Reports:** Multiple bank accounts, deposits/withdrawals/transfers, cheque tracking (pending/cleared/bounced), day book, receivable/payable ageing (`0-30`, `31-60`, `61-90`, `90+`), party/item profit reports, FY close & period lock, PDF/Excel report exports.
3. **Phase 7 — GST Compliance:** GSTR-1 section summaries (B2B, B2CL, B2CS, CDNR, HSN) + GST portal JSON export, GSTR-3B summary, TDS/TCS, Composition scheme, and later E-Invoice (IRP) + E-Way Bill sandbox integrations.

---

## Priority 3: Offline Sync, Mobile/POS, Growth & Launch (Phases 8–10)

1. **Phase 8 — Offline-First & Mobile/POS:**
   - Either add a React Native mobile app (WatermelonDB/SQLite) or IndexedDB offline queue in PWA, backed by a server sync API (`device_id`, reserved number ranges per device, change-log cursor, tombstones, idempotency).
   - Full-screen POS billing + ESC/POS Bluetooth/USB thermal printing + barcode scanner.
2. **Phase 9 — Growth & Integrations:** WhatsApp/SMS payment reminders, Razorpay/UPI payment links + webhooks, online catalogue link, CA read/export portal, Google Drive / full JSON backup & restore, public API keys + webhooks.
3. **Phase 10 — Production Hardening:** Postgres RLS policies, field-level encryption (PAN/bank), DPDP export/deletion, CI/CD, load tests (p95 < 500 ms), subscription plans & billing, monitoring/alerts.
