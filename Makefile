.PHONY: dev dev-external db run

# Bundled Postgres (Docker) + Rust API on :8000 + Next.js on :3000, with live reload
dev: db run

# Your own database: set DATABASE_URL in backend/.env (Neon, RDS, Supabase…)
dev-external: run

# Start only the bundled Postgres and wait until it accepts connections
db:
	docker compose --profile local-db up -d --wait db

# Ctrl+C stops both: background jobs ignore Ctrl+C in scripts, so the trap
# kills the whole process group instead.
run:
	@trap 'trap - INT TERM EXIT; kill 0' INT TERM EXIT; \
	(cd backend && cargo run -p ullm-api) & \
	(cd frontend && npm run dev) & \
	wait
