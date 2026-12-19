# BillBook — Repository Context & AI Engineering Guide

This file provides immediate context for any AI assistant or engineer continuing work on **BillBook** without needing to re-scan the entire codebase from scratch.

---

## 1. Repository Layout & Git State

- **Workspace root:** `/Users/mac/Desktop/BILLBOOK`
- **Actual git project root:** `/Users/mac/Desktop/BILLBOOK/BILLBOOK`
- **Git status (as of 2026-12-19):** On branch `main` at `043b23c Initial commit`. Almost all application files (`apps/`, `Cargo.toml`, `package.json`, `docker-compose.yml`, etc.) are currently **uncommitted/untracked** in the working tree. Commit a clean baseline before large refactors.

```
BILLBOOK/
├── Cargo.toml                  # Rust workspace (members = ["apps/api"])
├── Cargo.lock
├── package.json                # Root pnpm/npm scripts (check, dev:api, dev:web, build)
├── pnpm-workspace.yaml
├── docker-compose.yml          # Local PostgreSQL 17 (db/user/pass = billbook)
├── neon.ts                     # Neon branch TTL config (auth: false)
├── .env.example                # API_ADDRESS, CORS_ALLOWED_ORIGINS, DATABASE_URL, JWT_SECRET
├── README.md                   # Accurate operational notes on implemented behavior
└── apps/
    ├── api/                    # Rust backend (Axum + SQLx + utoipa)
    │   ├── Cargo.toml
    │   ├── migrations/         # 12 SQL migrations (20261217000001..20261217000012)
    │   └── src/main.rs         # Entire API server + 5 unit tests (4,767 lines)
    └── web/                    # React + Vite + PWA frontend
        ├── package.json
        ├── vite.config.ts      # Vite + VitePWA (static precache only)
        └── src/
            ├── main.tsx        # QueryClientProvider mount
            ├── App.tsx         # Auth + 12-tab SPA (1,361 lines)
            ├── App.css
            └── index.css
```

---

## 2. Tech Stack (Actual vs. PRD Recommendation)

> **Important:** The PRD (`Version 1.0`) *recommended* NestJS/Prisma/Redis/S3/Next.js/React Native. The codebase intentionally uses a **Rust + React/Vite + PostgreSQL** stack instead:

| Layer | Implemented Stack | Notes |
|---|---|---|
| **Backend API** | Rust (edition 2024), `axum` 0.8, `sqlx` 0.8 (`tls-rustls`), `utoipa` 5 + Swagger UI | Single file `apps/api/src/main.rs`. Swagger UI at `/docs`, OpenAPI at `/openapi.json`. |
| **Database** | PostgreSQL 17 (local Docker or Neon) | 12 SQLx migrations auto-run on API startup (`sqlx::migrate!("./migrations")`). |
| **Auth** | Email + password (`argon2`), JWT access tokens (`15m`), rotated UUID refresh tokens (`30d`, SHA-256 hashed in `refresh_sessions`) | Requires `JWT_SECRET` >= 32 bytes at startup or panics. |
| **Web Frontend** | React 19, TypeScript ~7.0, Vite 8, `@tanstack/react-query` v5, `vite-plugin-pwa`, `oxlint` | `@tanstack/react-router` is installed in `package.json` but not wired yet (`App.tsx` uses `useState` tabs). |
| **Mobile / Cache / Storage** | Not present yet | No React Native app, no Redis/BullMQ, no S3 object storage. |

---

## 3. Verification Commands

Run from `/Users/mac/Desktop/BILLBOOK/BILLBOOK`:

```bash
# Rust API unit tests (currently 5 tests pass; does not require DB)
cargo test -p api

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
4. **Idempotency on Financial Writes:**
   - `POST /invoices/finalize`, `POST /purchases/finalize`, `POST /purchases/returns`, `POST /invoices/returns`, `POST /payments`, and `POST /expenses` all require `Idempotency-Key` header, store SHA-256 `request_hash` in `idempotency_records`, return `409` on payload mismatch or in-flight collision, and replay the stored response (`200 OK`) on matching retry.
5. **Sequential Document Numbering:**
   - `number_series` uses `INSERT ... ON CONFLICT (business_id, document_type, financial_year) DO UPDATE SET next_number = next_number + 1 RETURNING ...` inside the DB transaction to avoid duplicates/gaps under concurrency. Indian FY is Apr–Mar (`YYYY/YY`).
   - Prefixes in use: `INV` (`invoice`), `PUR` (`purchase`), `PR` (`purchase_return`), `CN` (`sales_return`).
6. **Tenant Isolation & RBAC:**
   - Every read/write scopes by `X-Business-ID` header checked against `memberships` (`verified_business_id`, `verified_writer_business_id`).
   - Roles in schema: `owner`, `admin`, `salesperson`, `accountant`, `viewer`.
   - `viewer`: read-only.
   - `salesperson`: can write parties, items, invoices, sales returns.
   - `owner`, `admin`, `accountant`: can also write purchases, purchase returns, payments, expenses.
   - **Note:** Postgres Row-Level Security (RLS) is **not** enabled yet; isolation relies on application queries.

---

## 5. Known Quirks & Technical Debt to Know Immediately

1. **Monolithic Source Files:** `apps/api/src/main.rs` is 4,767 lines and `apps/web/src/App.tsx` is 1,361 lines. Splitting into domain modules (`auth`, `businesses`, `parties`, `items`, `sales`, `purchases`, `returns`, `payments`, `expenses`, `reports`, `accounting`) should be done early before adding Phases 5–7.
2. **Missing Business List / Switcher Endpoint:** `POST /api/v1/businesses` exists, but **`GET /api/v1/businesses` does not exist**. `apps/web` relies solely on `localStorage.getItem('billbook-business-id')`. Logging in on a fresh browser/device leaves the user stuck without their existing business ID.
3. **Payment Mode Accounting Inconsistency:**
   - `create_expense` credits `1000` (Cash) for `"cash"` and `1010` (Bank) for `"upi" | "card" | "bank" | "cheque"`.
   - `finalize_invoice`, `finalize_purchase`, and `create_payment` currently hardcode account **`1000` (Cash in hand)** even when `payment_mode` is `upi`/`bank`/`card`/`cheque`!
4. **Unused Pre-Created Schema Tables & Columns:**
   - `audit_log` table exists (`01`), but `main.rs` **never inserts into `audit_log`**, and several `created_by` / `actor_user_id` columns are passed `NULL` or omitted.
   - `tax_rules` table exists (`02`), unused.
   - `parties` columns (`credit_limit_minor`, `credit_period_days`, `billing_address`, `shipping_address`, `notes`) exist (`02`), not exposed in `Party` / `PartyCreate`.
   - `items` columns (`item_type`, `mrp_minor`, `tax_inclusive`, `opening_stock`) exist (`02`), not exposed in `Item` / `ItemCreate`.
   - `stock_ledger` columns (`godown_id`, `batch_id`, `serial_number`) exist (`03`), unused.
   - `transactions` columns (`round_off_minor`, `cancelled_at`, `cancellation_reason`) exist (`02`), unused (all created transactions are immediately `'finalized'`; no drafts/edits/cancellations yet).
5. **COGS Snapshot Limitation:** Sales record `unit_cost_minor` from `items.purchase_price_minor` at invoice time (price snapshot, not FIFO or weighted-average). `FinancialStatements` surfaces `uncosted_invoice_count` warnings when historical/zero-cost lines exist.
6. **GST Aggregate Limitation:** `tax_minor` is stored as a single aggregate number; CGST/SGST/IGST/Cess split is not implemented yet. `GET /api/v1/reports/gst-register.csv` explicitly labels output as `aggregate_tax_minor_not_split_by_component` and warns it is not filing-ready.
7. **No Logout in Web UI:** `App.tsx` clears tokens on 401 refresh failure, but has no Sign Out button.
8. **Offline Behavior:** PWA precaches static assets only; `api()` throws immediately when `!navigator.onLine`, and a banner warns users that offline changes are not queued or saved.
