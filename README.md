<div align="center">

# 🌐 Unified LLM

### One OpenAI- & Anthropic-compatible API in front of every provider — with keys, budgets, guardrails and a dashboard.

Call 100s of models (OpenAI, Anthropic, Bedrock, Vertex) through **one endpoint**, then manage
**who** can use them, **how much** they can spend, and **what** they're allowed to send — from a
LiteLLM-style admin dashboard.

![Rust](https://img.shields.io/badge/Rust-CE412B?style=for-the-badge&logo=rust&logoColor=white)
![Next.js](https://img.shields.io/badge/Next.js-000000?style=for-the-badge&logo=nextdotjs&logoColor=white)
![TypeScript](https://img.shields.io/badge/TypeScript-3178C6?style=for-the-badge&logo=typescript&logoColor=white)
![PostgreSQL](https://img.shields.io/badge/PostgreSQL-4169E1?style=for-the-badge&logo=postgresql&logoColor=white)
![Docker](https://img.shields.io/badge/Docker-2496ED?style=for-the-badge&logo=docker&logoColor=white)

![Stars](https://img.shields.io/github/stars/tajbaba999/unified-llm?style=flat-square)
![Issues](https://img.shields.io/github/issues/tajbaba999/unified-llm?style=flat-square)
![Last commit](https://img.shields.io/github/last-commit/tajbaba999/unified-llm?style=flat-square)

**[✨ Features](#-features) · [⚡ Quick start](#-quick-start) · [🔌 Call the gateway](#-call-the-gateway) · [🧑‍💼 Dashboard](#-admin-dashboard) · [🚢 Deploy](#-deploy) · [📚 API docs](#-api--docs)**

</div>

---

## ✨ Features

| | |
|---|---|
| 🔌 **One API, many providers** | OpenAI-compatible (`/v1/chat/completions`, `/v1/embeddings`, `/v1/responses`, `/v1/images/*`, `/v1/audio/*`, `/v1/rerank`, `/v1/moderations`) **and** Anthropic-compatible (`/v1/messages`) — routed to the right provider with fallbacks and retries. |
| 💰 **Budgets at 3 levels** | Spend caps per **key**, per **user** and per **team**, checked on every request. Shared team pool, individual per-member caps, or **both at once**. Budgets reset on a schedule (e.g. every 30 days). |
| 🛡️ **Guardrails** | LiteLLM-style, selectable per request: PII masking/blocking, keyword & regex rules, or a moderation model. |
| 🎛️ **Admin dashboard** | Manage users, teams, keys, providers, models, usage and logs from the browser — no YAML. |
| 💬 **Playground** | Pick a model and chat; the reply shows which provider answered, the cost and the latency. |
| 📊 **Usage & logs** | Spend by model / user / tag, per-request logs with the full prompt & reply, and a Prometheus `/metrics` endpoint. |
| 🪝 **Logging integrations** | Mirror request logs to **Langfuse**, **Datadog** or any **OpenTelemetry** collector. |
| 🔐 **Auth & roles** | Email/password or **SSO (OIDC)**, with role-based access (admins, viewers, internal users) and teams. |

### Supported providers

| Provider | Notes |
|---|---|
| **OpenAI / OpenAI-compatible** | OpenAI and any OpenAI-shaped endpoint |
| **Anthropic** | Claude models, native `/v1/messages` |
| **Amazon Bedrock** | AWS-hosted models |
| **Google Vertex AI** | GCP-hosted models |

---

## ⚡ Quick start

```bash
cd frontend && npm install && cd ..        # first time only
cp backend/.env.example backend/.env       # first time only
make dev
```

Starts Postgres in Docker, the **API** on http://localhost:8000 and the **dashboard** on
http://localhost:3000, both with live reload. `Ctrl+C` stops both. Log in with the default admin
**`admin@example.com` / `admin`**.

<details>
<summary><b>Use your own database (Neon, RDS, Supabase…)</b></summary>

Set `DATABASE_URL` in `backend/.env` and run `make dev-external` (skips the Docker Postgres).
</details>

<details>
<summary><b>Run the whole stack in Docker</b></summary>

```bash
docker compose --profile local-db --profile local-redis up --build
```
Bringing your own Redis/DB? Set `REDIS_URL` / `DATABASE_URL` and drop the matching `--profile`.
</details>

---

## 🔌 Call the gateway

Point any OpenAI or Anthropic SDK at the gateway and swap the API key for a Unified LLM key
(`sk-ullm-…`, created in the dashboard). In production it's the same, under your own domain.

**cURL**
```bash
curl http://localhost:8000/v1/chat/completions \
  -H "Authorization: Bearer sk-ullm-..." \
  -H "Content-Type: application/json" \
  -d '{
    "model": "gpt-4o-mini",
    "messages": [{"role": "user", "content": "Hello!"}],
    "guardrails": ["pii-mask"]
  }'
```

**Python — OpenAI SDK**
```python
from openai import OpenAI

client = OpenAI(base_url="http://localhost:8000/v1", api_key="sk-ullm-...")
resp = client.chat.completions.create(
    model="gpt-4o-mini",
    messages=[{"role": "user", "content": "Hello!"}],
)
print(resp.choices[0].message.content)
```

**Python — Anthropic SDK**
```python
from anthropic import Anthropic

client = Anthropic(base_url="http://localhost:8000", api_key="sk-ullm-...")
msg = client.messages.create(
    model="claude-3-5-sonnet",
    max_tokens=256,
    messages=[{"role": "user", "content": "Hello!"}],
)
print(msg.content)
```

Every response carries `x-ullm-provider`, `x-ullm-model`, `x-ullm-guardrails` and `x-ullm-cache`
headers so you can see which provider answered and whether the result was cached.

---

## 🧑‍💼 Admin dashboard

The dashboard at http://localhost:3000 is where you run the proxy day to day:

- **Teams** — add/remove members, set a shared pool **and** per-member caps, see each member's spend.
- **Keys** — issue `sk-ullm-…` keys scoped to a user or team, with their own budget and model allowlist.
- **Providers / Models** — add a provider key, **Test** it in one click, enable models.
- **Usage / Logs** — charts and per-request detail (with guardrail masking applied).
- **Playground** — try a model live.

### 🧪 Demo / seed data

Populate a database with demo users, teams, keys and ~800 fake requests so every chart and the
Logs page look alive:

```bash
psql "$DATABASE_URL" -f backend/scripts/demo_seed.sql
```

Creates 7 login users (all password `Password123!`), two teams (shared pool + per-member caps) and
usable API keys. Idempotent, and it only touches its own rows. Throwaway data — don't reuse the
credentials.

---

## 🚢 Deploy

Runs on a single **EC2** host with **Docker Compose** (`deploy/compose.prod.yaml`), behind
**Caddy** for automatic HTTPS. Images come from **ECR**; all config/secrets live in **AWS
Parameter Store** under `/unified-llm/*`, which `deploy/deploy.sh` reads into `.env` on each
deploy. Migrations run automatically on API startup.

**Required** params include `API_DOMAIN`, `APP_DOMAIN`, `ULLM_MASTER_KEY`, `ULLM_ENCRYPTION_KEY`,
and either `DATABASE_URL` (external DB) or `POSTGRES_PASSWORD` (bundled Postgres). **Optional** ones
turn on SSO (`SSO_ISSUER`…), logging (`LANGFUSE_PUBLIC_KEY`, `DD_API_KEY`,
`OTEL_EXPORTER_OTLP_ENDPOINT`), caching and budget alerts — see `deploy/compose.prod.yaml`.

A push to `main` builds the images and runs `deploy.sh` on the server via SSM.

> ⚠️ Change the default `admin@example.com` / `admin` login (`ADMIN_EMAIL` / `ADMIN_PASSWORD`)
> before exposing the app.

---

## 📚 API & docs

- **Swagger UI:** `/api/v1/swagger-ui` — raw spec at `/api/v1/api-docs/openapi.json`.
- **Auth:** dashboard uses an `ullm_session` cookie; direct API calls use
  `Authorization: Bearer <api key>` (or the master key for admin endpoints). Anthropic SDKs'
  `x-api-key` header works too.

---

## 🗂️ Repository layout

```
backend/     Rust workspace — core, api (admin + auth), gateway (/v1) — + SQL migrations & scripts
frontend/    Next.js dashboard
deploy/      Production Compose file, Caddyfile and deploy.sh
```
