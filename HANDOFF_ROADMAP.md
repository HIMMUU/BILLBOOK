# BillBook — Continuation & Handoff Roadmap

This document tells the next AI/developer **what to build next and in what order** to advance BillBook toward the PRD MVP (Phases 1–4 + GST summaries + offline/print readiness) without breaking existing accounting guarantees.

---

## Completed Foundation (`Priority 0` — Done on 2026-12-19)

- [x] Committed clean baseline (`f5a2e24`) and modularized `apps/api/src/` (`main.rs`, `error.rs`, `helpers.rs`, `auth.rs`, `businesses.rs`, `parties.rs`, `items.rs`, `sales.rs`, `purchases.rs`, `payments.rs`, `expenses.rs`, `reports.rs`) and `apps/web/src/` (`types.ts`, `lib/api.ts`, `components/`, `pages/`).
- [x] Added `GET /api/v1/businesses` + web header business switcher & Dashboard business list.
- [x] Added `POST /api/v1/auth/logout` + Sign Out button in web header.
- [x] Unified `payment_account_code` (`1000` Cash vs `1010` Bank for `upi`/`card`/`bank`/`cheque`) across `finalize_invoice`, `finalize_purchase`, `create_payment`, and `create_expense`, and exposed `payment_mode` + line discounts in Sales/Purchases UI.
- [x] Wired `audit_log` writes (`before_data`/`after_data`/`actor_user_id`/`idempotency_key`) and `created_by` across mutations.
- [x] Added GSTIN Mod-36 checksum validation + state code derivation, PAN validation, Party & Item `PUT` updates, Party/Item/Transaction search & filters, and `GET /api/v1/payments`.

---

## Priority 0.5: Automated Postgres Integration Tests (Next Immediate Step)

- Add Rust integration tests (`apps/api/tests/`) against a test PostgreSQL database covering:
  - Cross-tenant 403 isolation across two businesses.
  - RBAC matrix enforcement (`viewer`, `salesperson`, `accountant`, `admin`, `owner`).
  - 50 concurrent `POST /invoices/finalize` requests producing 50 unique sequential invoice numbers.
  - Idempotency replay (`200`) and payload-mismatch conflict (`409`).
  - Full accounting reconciliation: invoice + partial payment + sales return + purchase + purchase return + expense -> balanced Trial Balance and P&L / Balance Sheet (`balance_difference_minor == 0`).
- Add a GitHub Actions CI workflow (`.github/workflows/ci.yml`) running `cargo test`, `cargo clippy`, `pnpm lint:web`, and `pnpm build:web`.

---

## Priority 1: Complete MVP Core (Close Phases 1–4 Gaps)

1. **Real GST Split (CGST / SGST / IGST / Cess) & Tax Engine (Phase 3 & 7):**
   - Migration adding `cgst_minor`, `sgst_minor`, `igst_minor`, `cess_minor` on `transaction_lines`, `transactions`, `sales_return_lines`, and `purchase_return_lines`.
   - Use `businesses.state_code` vs `place_of_supply` (defaulting from party GSTIN/state) to split tax into CGST+SGST (intra-state) vs IGST (inter-state).
   - Seed/wire `tax_rules` and split `2100` / `1300` into CGST/SGST/IGST accounts so GSTR-1 / GSTR-3B summaries become accurate.
2. **Complete Party & Item Masters (Phase 2):**
   - Soft-delete endpoints (`DELETE /parties/{id}`, `DELETE /items/{id}`) checking references.
   - Party opening balance (posted via `party_ledger` + opening journal) and billing/shipping addresses.
   - Item `opening_stock` (posted to `stock_ledger`), `tax_inclusive` pricing toggle, barcode input in UI, and CSV bulk import/export with validation report.
   - Wire `pg_trgm` GIN indexes for fast search at 50k+ items.
3. **Complete Sales & Purchase Flows (Phase 3 & 4):**
   - Draft transactions (`status = 'draft'`), edit draft, and cancel finalized invoice/purchase (`status = 'cancelled'` with stock/ledger/journal reversal + `audit_log`).
   - Round-off (`round_off_minor`), additional charges (freight/packing), due date & notes/terms in UI, and configurable stock-out policy (`block` / `warn` / `allow`).
   - Printable A4 & 3-inch thermal invoice templates + UPI QR (`upi://pay?...`) + amount in words + PDF/WhatsApp share.
   - Quotations / Estimates / Sales Orders / Delivery Challans / Purchase Orders with conversion flows.
   - Cancel payment (re-opens allocations) and multi-invoice auto-allocation (oldest-first) in UI.
4. **User/Role Administration & Auth (Phase 1):**
   - Member invitation, listing, and role management endpoints + UI.
   - Business settings update endpoint (`PUT /api/v1/businesses/{id}`) + configurable `number_series` UI.
   - Mobile + OTP login flow (5-min expiry, max 5 attempts, rate-limited).
   - English + Hindi i18n framework.

---

## Priority 2: Inventory Depth, Banking & GST Filing Reports (Phases 5–7)

1. **Phase 5 — Inventory:** Weighted-average (and optional FIFO) costing engine replacing the `purchase_price_minor` snapshot; stock adjustments (`damage`/`loss`/`found`); item-wise stock ledger UI; batch/expiry & serial/IMEI UI; multi-godown & stock transfers.
2. **Phase 6 — Accounting & Reports:** Multiple bank accounts, deposits/withdrawals/transfers, cheque tracking (pending/cleared/bounced), day book, receivable/payable ageing (`0-30`, `31-60`, `61-90`, `90+`), party/item profit reports, FY close & period lock, PDF/Excel report exports.
3. **Phase 7 — GST Compliance:** GSTR-1 section summaries (B2B, B2CL, B2CS, CDNR, HSN) + GST portal JSON export, GSTR-3B summary, TDS/TCS, Composition scheme, and E-Invoice (IRP) + E-Way Bill sandbox integrations.

---

## Priority 3: Offline Sync, Mobile/POS, Growth & Launch (Phases 8–10)

1. **Phase 8 — Offline-First & Mobile/POS:** React Native mobile app (WatermelonDB/SQLite) or IndexedDB offline queue in PWA, backed by server sync (`device_id`, per-device number ranges, change-log cursor, tombstones); POS mode + ESC/POS Bluetooth/USB thermal printing + barcode scanner.
2. **Phase 9 — Growth & Integrations:** WhatsApp/SMS reminders, Razorpay/UPI payment links + webhooks, online catalogue link, CA read/export portal, backup & restore, public API keys + webhooks.
3. **Phase 10 — Production Hardening:** Postgres RLS policies, field-level encryption (PAN/bank), DPDP export/deletion, load tests (p95 < 500 ms), subscription plans & billing, monitoring/alerts.
