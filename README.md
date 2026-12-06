# unified-llm

Rust API (`backend/`) and Next.js dashboard (`frontend/`).

## Run locally

```bash
cd frontend && npm install && cd ..        # first time only
cp backend/.env.example backend/.env       # first time only
make dev
```

This starts Postgres in Docker, the API on http://localhost:8000 (Swagger UI at `/swagger-ui`)
and the app on http://localhost:3000, both with live reload. Ctrl+C stops both.

Sign in at http://localhost:3000/login with `ADMIN_EMAIL` / `ADMIN_PASSWORD` from `backend/.env`.
That admin is created on startup whenever there is no active admin; create everyone else under **Users**.

To run the whole stack in Docker instead: `docker compose up --build` (same dev admin, set in
`docker-compose.yaml`).

## Roles

Who may do what lives in one place: `backend/crates/core/src/permissions.rs`. The API checks permissions
(never roles) on every endpoint, and the dashboard shows only what `/api/v1/auth/me` says you may do.

| Role   | Can |
| ------ | --- |
| admin  | everything |
| viewer | see users, all API keys and usage; change nothing |
| member | create and revoke their own API keys, see their own usage |
