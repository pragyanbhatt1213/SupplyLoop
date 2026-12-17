# Backend integration

## SL:HEALTH

**Implemented.** Public `GET /health` takes no body or credentials. This operational route lives outside the shared `/api` prefix. The Axum handler `api::health::health` runs `SELECT 1` through the shared pool. It has no business-service or table dependency. The API starts serving only after `0001_identity.sql` succeeds.

```sh
curl -i http://127.0.0.1:8080/health
```

A successful probe returns HTTP 200 and `{"status":"ok","database":"up"}`. A failed probe or exhausted time budget returns HTTP 503 with this shape:

```json
{"error":{"code":"DATABASE_UNAVAILABLE","message":"Database temporarily unavailable","request_id":"<generated UUID>","details":{"database":"down"}}}
```

Every response carries `X-Request-ID`. Search the API's JSON stdout for that UUID to find the HTTP span, status and latency. The server generates the ID even when the caller supplies a header. Unknown routes return JSON 404 and unsupported methods return JSON 405.

**Integration test.** `tests/foundation.rs::identity_migrations_and_health` applies and reruns the migration in a clean schema, exercises database constraints, and sends requests through the router before and after closing its real pool. See the root README for test setup.

**Verified locally.** With stable Rust 1.99.1 and a disposable PostgreSQL 16.9 cluster, the compiled API served HTTP 200 over loopback. Stopping PostgreSQL while the API was serving produced HTTP 503 with the same request ID in the body, header and JSON log. An invalid database URL exited with code 1 and identified the setting. Formatting, the locked build, Clippy with warnings denied, and both tests passed (2 passed, 0 failed, 0 ignored). Standalone Compose v2 validated the configuration. A Docker Engine startup and a hosted GitHub Actions run remain unverified.

**Proposed.** The shared draft's authentication, catalog, inventory, order, planning, transfer and AI operations belong to later phases. No frontend change is needed for this operational endpoint.
