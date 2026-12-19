# BillBook

BillBook is a mobile-first billing and accounting system for Indian small businesses.

## Stack

- Frontend: React, Vite, TanStack Router/Query, PWA
- Backend: Rust, Axum, SQLx, utoipa
- Database: PostgreSQL
- Infrastructure: Docker Compose for local services

## Development

Neon local setup:

```bash
neon env pull
neon deploy
```

The Rust API reads `DATABASE_URL` from `.env.local` and uses TLS.
Set `CORS_ALLOWED_ORIGINS` to a comma-separated list of deployed web origins;
local Vite origins are allowed outside production. Set `BILLBOOK_ENV=production`
to disable localhost origins; production browser origins must be listed in
`CORS_ALLOWED_ORIGINS`. JSON request bodies are capped at 1 MiB.

Start PostgreSQL:

```bash
docker compose up -d postgres
```

Copy environment variables:

```bash
cp .env.example .env
cp apps/web/.env.example apps/web/.env.local
```

Set `VITE_API_URL` in `apps/web/.env.local` to the deployed API base URL in
production (for example, `https://api.example.com/api/v1`).

Start the API:

```bash
pnpm dev:api
```

Start the web app:

```bash
pnpm dev:web
```

The API health endpoint is available at `http://localhost:3000/api/v1/health`.
Swagger UI is available at `http://localhost:3000/docs`.

Invoice finalization requires a bearer access token, `X-Business-ID`, and a unique
`Idempotency-Key`. It posts stock, payment, party-ledger, and balanced journal
entries in one database transaction. Configure `JWT_SECRET` with at least 32
bytes; the API exits at startup if it is missing or too short.

`GET /api/v1/transactions` returns the latest 100 business transactions with
derived payment status. Sales invoices can be finalized from the Sales screen
and printed from the generated invoice view. `POST /api/v1/purchases/finalize`
records a supplier bill, stock receipt, payable, and optional initial payment
atomically. `POST /api/v1/payments` records idempotent customer receipts and
supplier payments; payments can allocate to outstanding invoices or purchase
bills, and unallocated supplier payments are recorded as advances.
Purchase returns are available in the Purchase returns screen. `GET
/api/v1/purchases/{purchase_id}/returnable-lines` lists remaining source
quantities, and `POST /api/v1/purchases/returns` records an idempotent return
with its source-line quantities and return date. The return posts the stock
reversal, supplier credit, and GST/inventory journal atomically; it reduces the
purchase's payable balance without being treated as a cash payment.
Sales returns are available in the Sales returns screen for customer-linked
invoices. `GET /api/v1/invoices/{invoice_id}/returnable-lines` lists remaining
quantities, and `POST /api/v1/invoices/returns` issues an idempotent credit note.
It restores returned stock, reverses output GST and sales, and reduces the
customer's receivable atomically; the credit note is not a cash refund.
Expenses can be entered against a business expense category; each write is
idempotent and posts a balanced journal entry to cash or bank.
The Reports screen includes month-to-date sales, purchases, expenses, GST output
and input summaries, outstanding balances, a low-stock count, and a posted-entry
trial balance. It also provides a profit-and-loss statement for a selected date
range and a balance sheet as of a selected date. New invoices record cost of
goods sold using the item's purchase price at sale time; this is a price snapshot,
not a weighted-average inventory costing method. Historical invoices with
unknown costs are not assigned fabricated costs and are flagged in reports.

The Reports screen exports sales and purchase GST registers as CSV, including
sales credit notes and purchase returns as negative lines. These are internal
registers only: tax is retained as an aggregate and is not split into CGST,
SGST, IGST, or cess, so the exports are not filing-ready GST returns.

Business members with the `viewer` role have read-only access. Salespeople may
create parties/items, invoices, and sales credit notes; accountants, admins, and
owners may create purchases, purchase returns, payments, and expenses. Role
administration/invitations are not yet exposed in the UI.

The PWA caches static app resources but does not queue financial operations
offline. The app warns users when offline and explicitly reports that unsent
changes are not saved rather than showing a queued operation as finalized.
Party statements expose ledger activity and running balances. Item setup
captures GST rate and low-stock threshold, and the Inventory screen derives
on-hand quantities from finalized stock movements.
