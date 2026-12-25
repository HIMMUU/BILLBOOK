# BillBook Backend Load Balancer & Production Runtime

```text
Internet / Clients
        │
        ▼
  Nginx / Caddy L7 Load Balancer  (least_conn, failover, edge rate limit, gzip)
        ├── api-1:3000  (x-instance-id: api-1)
        ├── api-2:3000  (x-instance-id: api-2)
        └── api-3:3000  (x-instance-id: api-3)
                │
                ▼
         PostgreSQL (pooled)
```

## What's Included

### 1. L7 Load Balancing & Failover
- **`infra/nginx/nginx.conf`** — `least_conn` upstream balancing across 3 API replicas with `keepalive 64`, passive health failover (`max_fails=3`, `fail_timeout=15s`, `proxy_next_upstream`), per-IP rate-limit zones (`auth`, `api`, `pdf`), extended PDF timeouts, JSON access logs with `instance_id` & `request_id`, and internal-only `/metrics`.
- **`infra/caddy/Caddyfile`** — Alternative zero-config auto-TLS reverse proxy with **active** `/readyz` health checks (`health_interval 10s`).
- **`docker-compose.prod.yml`** — Runs `postgres`, `api-1`, `api-2`, `api-3` (with `stop_grace_period: 20s`, resource caps, and `SUMMARY_CACHE_TTL_SECS=0` so replicas never serve stale dashboard totals), and `nginx` on `:8080`.

### 2. In-Process High-Level Backend Processes (`apps/api/src/`)
| Module | Responsibility |
| --- | --- |
| `config.rs` | Env-driven config with safe bounds (`DB_*`, `MAX_CONCURRENT_*`, `*_RATE_LIMIT_PER_MIN`, `SHUTDOWN_*`, `JOB_*`, `SUMMARY_CACHE_*`, `METRICS_TOKEN`). |
| `resilience.rs` | Sliding-window rate limiter (`429` + `Retry-After`), PostgreSQL **circuit breaker** (`Closed → Open → HalfOpen`), and **graceful shutdown drain** controller (`SIGTERM` / `SIGINT`). |
| `middleware.rs` | `x-request-id`, `x-instance-id`, security headers (HSTS in prod), **load shedding** semaphore (`503` + `Retry-After`), per-IP rate limiter, request timeout, and automatic per-business cache invalidation on writes. |
| `telemetry.rs` | Lock-free atomic metrics, cumulative latency histogram buckets, PDF render metrics, Prometheus **`GET /metrics`**, and **`GET /api/v1/system/status`**. |
| `cache.rs` | Bounded in-memory TTL cache for `GET /api/v1/reports/summary` (auto-invalidated on writes; set `SUMMARY_CACHE_TTL_SECS=0` in multi-replica deploys without Redis). |
| `jobs.rs` | Bounded async worker pool with retry/exponential backoff, dead-letter counters, graceful drain, and recurring scheduler (session/idempotency pruning & cache eviction). |

### 3. Health & Ops Endpoints
- `GET /healthz` / `GET /api/v1/health` — Fast liveness probe (includes `instance_id`).
- `GET /readyz` — Readiness probe for load balancers (`200` when ready, `503` immediately while draining or when DB/circuit breaker is unavailable).
- `GET /metrics` — Prometheus text exposition (in production requires `METRICS_TOKEN` Bearer auth; blocked from public traffic in Nginx/Caddy).
- `GET /api/v1/system/status` — JSON runtime snapshot (pool, circuit breaker, permits, cache, workers, counters; in production requires `METRICS_TOKEN`).
- `api --healthcheck` — Built-in zero-dependency Docker container health probe.

## Run Locally (3 Replicas Behind Nginx)

```bash
export JWT_SECRET="$(openssl rand -hex 32)"
docker compose -f docker-compose.prod.yml up --build -d

# Confirm load balancing distributes requests across api-1 / api-2 / api-3
for i in {1..6}; do
  curl -sI http://localhost:8080/api/v1/health | grep -i x-instance-id
done

# Inspect readiness & runtime status
curl -s http://localhost:8080/readyz
curl -s http://localhost:8080/api/v1/system/status
```

## Render Cloud Note
Render's **free** tier runs a single instance behind Render's built-in edge load balancer. Horizontal multi-replica scaling on Render activates automatically when upgrading the service plan and setting instance count > 1 (with `SUMMARY_CACHE_TTL_SECS=0`), or by deploying `docker-compose.prod.yml` / `infra/caddy/Caddyfile` on any VM or container cluster.
