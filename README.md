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

To use your own database (Neon, RDS, Supabase…) instead of the bundled one, set `DATABASE_URL`
in `backend/.env` and run `make dev-external`.

To run the whole stack in Docker instead: `docker compose --profile local-db --profile local-redis up --build`.
Using your own Redis? Set `REDIS_URL` and leave out `--profile local-redis` (same for the database).
