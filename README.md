# SupplyLoop

SupplyLoop uses one Rust backend and PostgreSQL for a retail inventory system and a workshop parts system. The API supports health checks, organization registration, cookie sessions and admin-managed staff accounts.

## Local startup

Install stable Rust (with rustfmt and Clippy), Docker Engine or Docker Desktop, and Docker Compose v2. From the repository root in PowerShell:

```powershell
Copy-Item .env.example .env
```

Edit `.env`. Set a fresh development password in `POSTGRES_PASSWORD` and the matching URL-encoded value in `DATABASE_URL`. Keep any existing `.env`. Compose reads database initialization settings when the named volume is first created. For an existing volume, use its current credentials.

```powershell
docker compose config --quiet
docker compose up -d --wait postgres
cd backend
cargo run --locked --bin api
```

From another terminal run `curl.exe -i http://127.0.0.1:8080/health` (use `curl` on Unix). The API binds to `127.0.0.1:8080` and PostgreSQL to `127.0.0.1:5432` by default. Ctrl+C drains HTTP requests and closes the pool. From the root, `docker compose stop postgres` stops the development database while retaining its volume.

## Database and API

Startup loads the environment (including a parent-directory `.env`), opens a PostgreSQL pool and applies embedded SQLx migrations before accepting traffic. The default pool limit is 10, acquisition times out after 3 seconds and the connection-plus-migration startup budget is 30 seconds. Each health probe has a 2-second budget including pool wait time.

SQLx records migration checksums and serializes concurrent migrators using a PostgreSQL advisory lock. The identity DDL and version record commit together. A startup crash before commit leaves the migration available for a retry. Add a new numbered migration to change an applied schema.

Queries use runtime SQLx functions. Compilation requires no database URL or offline query metadata. The integration suite validates SQL against real PostgreSQL. See the [backend integration record](backend/INTEGRATION.md) for the HTTP contract.

## Checks

### Optional development accounts

From `backend/`, run `cargo run --locked --bin seed_demo` against a loopback `supplyloop_dev` database. First set four distinct local passwords (12–256 bytes) in your ignored root `.env` or process environment.

| Organization | Account | Password variable |
|---|---|---|
| Loom Lane Fashion | admin@loomlane.example | DEMO_FASHION_ADMIN_PASSWORD |
| Loom Lane Fashion | staff@loomlane.example | DEMO_FASHION_STAFF_PASSWORD |
| Juniper Fleet Workshop | admin@juniperfleet.example | DEMO_FLEET_ADMIN_PASSWORD |
| Juniper Fleet Workshop | staff@juniperfleet.example | DEMO_FLEET_STAFF_PASSWORD |

Each seed run checks the same four identities and commits both organizations together. Existing passwords are retained. A collision with an existing account aborts the transaction. The API starts independently of this command.

### Local test database

For tests, create a **separate Compose project** from the repository root in a fresh PowerShell terminal. These overrides create a separate named volume, loopback port and database. They reuse the local credentials from your ignored `.env`.

```powershell
$env:POSTGRES_DB = 'supplyloop_test'
$env:POSTGRES_PORT = '55432'
docker compose -p supplyloop-test up -d --wait postgres
cd backend
# Use the user and URL-encoded password from your local .env in place of the placeholders.
$env:TEST_DATABASE_URL = 'postgres://USER:PASSWORD@127.0.0.1:55432/supplyloop_test'
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cd ..
docker compose -p supplyloop-test stop postgres
```

The integration test requires an explicit local `TEST_DATABASE_URL` naming `supplyloop_test` and creates its own randomly named schema. It removes that schema after success. A failed assertion leaves it available for diagnosis. The GitHub Actions backend job creates a fresh PostgreSQL service for every run.
