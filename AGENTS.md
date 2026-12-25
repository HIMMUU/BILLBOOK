# BillBook — Repository Context & AI Engineering Guide

This file provides immediate context for any AI assistant or engineer continuing work on **BillBook** without needing to re-scan the entire codebase from scratch.

---

## 1. Repository Layout & Git State

- **Workspace root:** `/Users/mac/Desktop/BILLBOOK`
- **Actual git project root:** `/Users/mac/Desktop/BILLBOOK/BILLBOOK`
- **Git baseline:** `f5a2e24` captured the initial monolith; subsequent commits on `main` contain the modularized backend/frontend and Priority 0 fixes.

```
BILLBOOK/
├── Cargo.toml                  # Rust workspace (members = ["apps/api"])
├── Cargo.lock
├── package.json                # Root pnpm/npm scripts (check, dev:api, dev:web, build)
├── pnpm-workspace.yaml
├── docker-compose.yml          # Local PostgreSQL 17 (db/user/pass = billbook)
├── Dockerfile                  # Multi-stage Rust API container (debian:bookworm-slim runtime)
├── .dockerignore
├── render.yaml                 # Render Blueprint (separate billbook-api & billbook-web services)
├── .github/workflows/ci.yml    # CI: cargo test, clippy -D warnings, pnpm lint:web, pnpm build:web
├── neon.ts                     # Neon branch TTL config (auth: false)
├── .env.example                # API_ADDRESS, CORS_ALLOWED_ORIGINS, DATABASE_URL, JWT_SECRET
├── README.md                   # Operational notes on implemented behavior
└── apps/
    ├── api/                    # Rust backend (Axum + SQLx + utoipa)
    │   ├── Cargo.toml
    │   ├── migrations/         # 15 SQL migrations (20261217000001..20261225000015)
    │   └── src/
    │       ├── main.rs         # Router, middleware (request-id, timeout, security headers, CORS), DB retry, pruning job, OpenAPI, unit tests
    │       ├── error.rs        # AppState (cached JWT keys, AuthRateLimiter, is_production), ApiError helpers
    │       ├── helpers.rs      # Tax/return/GST-split math, GSTIN/PAN/PIN/IFSC validation, pagination, amount-in-words, idempotency, number_series, batched journal & audit_log helpers
    │       ├── pdf.rs          # Zero-dependency pure-Rust A4 PDF 1.4 generator (JPEG logo & stamp/signature, bank/IFSC, terms, payment history, invoices/quotations & summary PDFs)
    │       ├── auth.rs         # signup, login, refresh, logout, rate limiting, spawn_blocking Argon2, single-query user+membership RBAC guards
    │       ├── businesses.rs   # slim list_businesses (has_logo/has_stamp_signature), get_business (full branding), create/update businesses
    │       ├── parties.rs      # create/update/list parties (paginated, contact_name, billing_address) + party_ledger
    │       ├── items.rs        # create/update/list items & inventory (paginated, description, hsn_sac, GST %), accounts
    │       ├── documents.rs    # shared invoice/doc types, batched resolve_document_lines & UNNEST inserts, post_finalized_invoice, detail/PDF (spawn_blocking), list_transactions (paginated)
    │       ├── quotations.rs   # create_quotation, list_quotations, convert_quotation_to_invoice
    │       ├── sales.rs        # finalize_invoice
    │       ├── sales_returns.rs # list_sales_returnable_lines, create_sales_return (UNNEST batch inserts)
    │       ├── purchases.rs    # finalize_purchase (batched item fetch + UNNEST), purchase returns (UNNEST)
    │       ├── payments.rs     # create_payment, list_payments
    │       ├── expenses.rs     # create_expense (batched journal lines), list_expenses
    │       └── reports.rs      # single-scan report_summary, trial_balance, financial_statements, sales-summary (JSON/spawn_blocking PDF/CSV), gst-register.csv
    └── web/                    # React + Vite + PWA frontend
        ├── package.json
        ├── vite.config.ts      # Vite + VitePWA (static precache only)
        └── src/
            ├── main.tsx        # ErrorBoundary + QueryClientProvider (staleTime 30s, retry 1)
            ├── App.tsx         # App shell, lazy-loaded routes with Suspense, business switcher, sign out, navigation
            ├── types.ts        # Shared TypeScript API models (slim BusinessMembership + full Business)
            ├── lib/            # api.ts (fetch + refresh wrapper, formatters, image normalizer), useDebouncedValue.ts
            ├── components/     # AuthScreen, SetupRequired, ErrorBoundary
            └── pages/          # Dashboard (lazy branding fetch), Parties/Items/Transactions (debounced search), Inventory, Quotations, Sales, DocumentBuilder, Purchases, DocumentReturns, Payments, Expenses, Reports
```

---

## 2. Tech Stack (Actual vs. PRD Recommendation)

> **Important:** The PRD (`Version 1.0`) *recommended* NestJS/Prisma/Redis/S3/Next.js/React Native. The codebase intentionally uses a **Rust + React/Vite + PostgreSQL** stack instead:

| Layer | Implemented Stack | Notes |
|---|---|---|
| **Backend API** | Rust (edition 2024), `axum` 0.8, `sqlx` 0.8 (`tls-rustls`), `utoipa` 5 + Swagger UI | Modularized under `apps/api/src/`. Swagger UI at `/docs`, OpenAPI at `/openapi.json`. |
| **Database** | PostgreSQL 17 (local Docker or Neon) | 15 SQLx migrations auto-run on API startup (`sqlx::migrate!("./migrations")`) with cold-start retry/backoff; includes `pg_trgm` GIN & performance indexes (`015`). |
| **Auth** | Email + password (`argon2` on `spawn_blocking`), cached JWT keys (`15m`), rotated UUID refresh tokens (`30d`, SHA-256 hashed in `refresh_sessions`), `/auth/logout`, in-memory IP `AuthRateLimiter` | Requires `JWT_SECRET` >= 32 bytes at startup or panics. Max password length: 128 bytes. |
| **Web Frontend** | React 19, TypeScript ~7.0, Vite 8, `@tanstack/react-query` v5, `vite-plugin-pwa`, `oxlint` | `@tanstack/react-router` is installed in `package.json` but `App.tsx` currently uses tab state. |
| **Mobile / Cache / Storage** | Not present yet | No React Native app, no Redis/BullMQ, no S3 object storage. |

---

## 3. Verification Commands

Run from `/Users/mac/Desktop/BILLBOOK/BILLBOOK`:

```bash
# Rust API unit tests (16 unit tests; does not require DB)
cargo test -p api

# Rust linter
cargo clippy -p api -- -D warnings

# Web lint (oxlint)
pnpm lint:web

# Web TypeScript check + Vite production + PWA build
pnpm build:web

# Combined check (lint + web build + cargo check)
pnpm check

# Start local Postgres
docker compose up -d postgres

# Run API (reads .env.local then .env)
pnpm dev:api

# Run Web dev server (port 5173)
pnpm dev:web
```

---

## 4. Core Domain & Accounting Invariants (Do Not Break)

1. **Money & Quantity Representation (No Floats in Storage/Calculations):**
   - Money is `BIGINT` in **minor units (paise)**: `1 INR = 100`.
   - Quantities are `BIGINT` in **thousandths (`*_minor`)**: `1.000 unit = 1000`.
   - Tax rates are `INTEGER` in **basis points**: `18.00% = 1800`.
   - Exception in schema: `items.low_stock_quantity` and `items.opening_stock` are `NUMERIC(18, 3)` in DB, converted `* 1000` to `*_minor` in API responses.
2. **Database-Enforced Balanced Double-Entry Journals:**
   - Migrations `05` and `07` define `DEFERRABLE INITIALLY DEFERRED` constraint triggers (`journal_entries_must_balance` and `posted_journal_headers_must_balance`). Every `posted` journal entry **must** have non-zero balanced debits == credits before transaction commit, or Postgres rejects the commit (`23514`).
3. **Seeded Chart of Accounts (per business, 17 accounts):**
   - `1000` Cash in hand (`cash`)
   - `1010` Bank account (`bank`)
   - `1100` Accounts receivable (`receivable`)
   - `1200` Inventory (`asset`)
   - `1300` GST input credit (`asset`)
   - `2000` Accounts payable (`payable`)
   - `2100` GST payable (`liability`)
   - `2200` Customer advances (`liability`)
   - `2300` Supplier advances (`asset`)
   - `4000` Sales (`income`)
   - `5000` Purchases (`expense`)
   - `5100`–`5500` Expense accounts (`Rent`, `Salaries`, `Utilities`, `Transport`, `Other expenses`)
   - `6000` Cost of goods sold (`expense`)
4. **Payment Mode Cash vs. Bank Routing:**
   - `payment_account_code(payment_mode)` routes `"cash"` to `1000` (Cash in hand) and `"upi" | "card" | "bank" | "cheque"` to `1010` (Bank account) consistently across invoices, purchases, payments, and expenses.
5. **Idempotency on Financial Writes:**
   - `POST /invoices/finalize`, `POST /purchases/finalize`, `POST /purchases/returns`, `POST /invoices/returns`, `POST /payments`, and `POST /expenses` all use `reserve_idempotency` / `complete_idempotency` in `helpers.rs`.
6. **Audit Logging & Actor Tracking:**
   - `write_audit_log` records `actor_user_id`, `action`, `entity_type`, `entity_id`, `before_data`, `after_data`, and `idempotency_key` into `audit_log` inside the same DB transaction on business, party, item, invoice, purchase, return, payment, and expense writes.
7. **Sequential Document Numbering:**
   - `next_document_number` in `helpers.rs` atomically increments `number_series` per Indian FY (`YYYY/YY`, Apr–Mar). Prefixes: `INV`, `PUR`, `PR`, `CN`, `QTN`.
8. **Tenant Isolation & RBAC:**
   - Every read/write scopes by `X-Business-ID` header checked against `memberships` (`verified_business_member`, `verified_writer_member`).
   - Roles: `owner`, `admin`, `salesperson`, `accountant`, `viewer`. Postgres Row-Level Security (RLS) is **not** enabled yet; isolation relies on application queries.

---

## 5. Remaining Limitations & Technical Debt

1. **No Live DB Integration Tests Yet:** Unit tests cover math, GSTIN/PAN validation, FY calculation, and payment routing, but automated tests against a real PostgreSQL instance (concurrency, RBAC matrix, trial balance reconciliation) are still needed.
2. **COGS Snapshot Limitation:** Sales record `unit_cost_minor` from `items.purchase_price_minor` at sale time (snapshot, not weighted-average or FIFO). `FinancialStatements` surfaces `uncosted_invoice_count` warnings.
3. **GST Component Split & Summaries:** `split_gst` in `helpers.rs` calculates exact `cgst_minor`, `sgst_minor`, and `igst_minor` from business state vs. place of supply (intra-state → CGST + SGST; inter-state → IGST; 0% → No GST). Both `GET /api/v1/reports/sales-summary.csv` (monthly/yearly) and `GET /api/v1/reports/gst-register.csv` include CGST, SGST, and IGST splits.
4. **Unused Schema Tables/Columns:** `tax_rules` (02), `parties.shipping_address`, `items.tax_inclusive`/`opening_stock`, `stock_ledger.godown_id`/`batch_id`/`serial_number`, `transactions.round_off_minor`/`cancelled_at`, `payments.cancelled_at` exist in DB migrations but are not yet wired.
5. **Offline Behavior:** PWA precaches static assets only; `api()` throws immediately when `!navigator.onLine`, and a banner warns users that offline changes are not queued or saved.
