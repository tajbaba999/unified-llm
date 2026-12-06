.PHONY: dev db

# Postgres (Docker) + Rust API on :8000 + Next.js on :3000, both with live reload.
# Ctrl+C stops both: background jobs ignore Ctrl+C in scripts, so the trap
# kills the whole process group instead.
dev: db
	@trap 'trap - INT TERM EXIT; kill 0' INT TERM EXIT; \
	(cd backend && cargo run -p ullm-api) & \
	(cd frontend && npm run dev) & \
	wait

# Start only Postgres and wait until it accepts connections
db:
	docker compose up -d --wait db
