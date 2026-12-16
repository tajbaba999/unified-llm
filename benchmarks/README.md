# Gateway Benchmarks — unified-llm vs LiteLLM

A head-to-head of **gateway overhead**: how much latency, throughput, and memory
cost the proxy itself adds — *not* the LLM. Both proxies are pointed at the same
instant mock upstream, so the model's own latency (identical for both) is excluded.

> **unified-llm** is Rust (axum, one process, all cores). **LiteLLM** is Python
> (FastAPI/uvicorn, one worker). The gap below is that architecture difference.

![unified-llm vs LiteLLM — gateway overhead benchmark](./comparison.png)

*Interactive version (light/dark aware): open [`comparison.html`](./comparison.html) in a browser.*

## TL;DR

| | unified-llm | LiteLLM | Factor |
|---|---|---|---|
| Per-request overhead (p50, 1 client) | **0.31 ms** | 10.60 ms | **~34× lower** |
| Throughput (50 clients) | **5,076 req/s** | 95 req/s | **~53× higher** |
| Peak memory under load | **19 MB** | 183 MB | **~10× less** |
| Tail latency p99 (50 clients) | **27.5 ms** | 677 ms | **~25× lower** |

All responses were HTTP `200` on both sides.

## What this measures (and what it doesn't)

Total latency a caller sees = **gateway overhead** + **provider latency**. The
provider (500 ms–5 s for a real model) is identical for both gateways and dwarfs
everything, so comparing *end-to-end* latency is meaningless. These tests replace
the provider with a mock that replies instantly, isolating the part the gateway
controls.

- ✅ Measured: proxy overhead, throughput per instance, memory, tail latency.
- ❌ Not measured / not claimed: that the *LLM calls* are faster. They aren't —
  same providers, same model latency.

## Setup

- **Machine:** single Apple Silicon laptop (macOS), everything local.
- **Upstream:** a ~20-line Node HTTP server returning a canned OpenAI
  chat-completion instantly (`mock.js`).
- **Auth:** both use the same `sk-…` master key.
- **unified-llm:** release build, one process, backed by local PostgreSQL 17 —
  and it still writes a usage record to the DB on every request.
- **LiteLLM** `1.113.5`: one worker (default), master-key mode (no DB).
- **Load tool:** [`oha`](https://github.com/hatoo/oha) `1.17`, each target warmed
  up before the measured run.

Request body (both):

```json
{"model":"mock-model","messages":[{"role":"user","content":"Say hi in one word."}]}
```

## Results

### Per-request overhead — 1 client (the fairest number)

No concurrency, so there's no queuing — this is the pure cost of passing one
request through the proxy.

| Metric | unified-llm | LiteLLM |
|---|---|---|
| avg | 0.31 ms | 10.99 ms |
| p50 | 0.31 ms | 10.60 ms |
| p99 | 0.38 ms | 15.30 ms |
| sequential req/s | 3,217 | 91 |

### Under load — 50 concurrent clients, 20 s

| Metric | unified-llm | LiteLLM |
|---|---|---|
| Throughput | 5,076 req/s | 95 req/s |
| Requests served in 20 s | 101,491 | 1,843 |
| p50 | 8.8 ms | 535.7 ms |
| p95 | 15.5 ms | 576.9 ms |
| p99 | 27.5 ms | 677.0 ms |
| max | 128 ms | 1,174 ms |

### Memory (RSS)

| State | unified-llm | LiteLLM |
|---|---|---|
| Idle | ~12 MB | ~60 MB |
| Peak under load | ~19 MB | ~183 MB |

## Why LiteLLM's latency balloons under load

A single Python worker is CPU-bound at ~95 req/s (the GIL serializes work), so 50
clients queue: `latency ≈ concurrency / throughput = 50 / 95 ≈ 526 ms`. That's
Little's law, not raw overhead — which is why the **1-client number (10.6 ms)** is
the honest per-request figure. unified-llm's single process uses all cores, so it
doesn't queue at this concurrency.

**Fair caveat:** LiteLLM can add workers (`--num_workers N`) to raise throughput,
at the cost of more memory and more processes. unified-llm already uses every core
in one process. The comparison above is single-instance, default config, on both.

## Reproduce

Requires: `cargo`, `node`, `oha`, PostgreSQL 17, and `uv` (for LiteLLM).

```bash
# 0. build the gateway
cd backend && cargo build --release --bin ullm-api && cd ..

# 1. local Postgres
export PATH="/opt/homebrew/opt/postgresql@17/bin:$PATH"   # macOS/brew
initdb --auth=trust --username=postgres -D /tmp/pgbench
pg_ctl -D /tmp/pgbench -o "-p 5433" -l /tmp/pgbench/pg.log start
createdb -h 127.0.0.1 -p 5433 -U postgres ullm_bench

# 2. mock upstream (returns an OpenAI completion instantly) on :9099
#    (a tiny node http server; see the benchmark harness)
node mock.js &

# 3. start the gateway (runs migrations on boot)
cd backend
DATABASE_URL=postgres://postgres@127.0.0.1:5433/ullm_bench \
ULLM_ENCRYPTION_KEY=$(openssl rand -hex 32) \
ULLM_MASTER_KEY=sk-bench-masterkey-0123456789abcdef \
PORT=8080 COOKIE_SECURE=false ./target/release/ullm-api &
cd ..

# 4. seed a mock provider + model + deployment
psql -h 127.0.0.1 -p 5433 -U postgres -d ullm_bench <<'SQL'
INSERT INTO providers (name, kind, base_url, enabled)
  VALUES ('mock','openai_compatible','http://127.0.0.1:9099/v1', true);
INSERT INTO models (name, enabled) VALUES ('mock-model', true);
INSERT INTO model_deployments (model_id, provider_id, upstream_model, weight, enabled)
  SELECT m.id, p.id, 'mock-model', 1, true FROM models m, providers p
  WHERE m.name='mock-model' AND p.name='mock';
SQL

# 5. LiteLLM pointed at the same mock + same master key, on :4000
uv venv --python 3.13 .venv && uv pip install --python .venv 'litellm[proxy]'
.venv/bin/litellm --config litellm_config.yaml --port 4000 &

# 6. load-test either gateway (swap the port: 8080 = unified-llm, 4000 = LiteLLM)
AUTH="Authorization: Bearer sk-bench-masterkey-0123456789abcdef"
echo '{"model":"mock-model","messages":[{"role":"user","content":"hi"}]}' > body.json

oha --output-format json -c 1  -n 3000 -m POST -D body.json \
  -H "$AUTH" -H "Content-Type: application/json" \
  http://127.0.0.1:8080/v1/chat/completions   # per-request overhead

oha --output-format json -c 50 -z 20s  -m POST -D body.json \
  -H "$AUTH" -H "Content-Type: application/json" \
  http://127.0.0.1:8080/v1/chat/completions   # throughput + tail latency
```

`litellm_config.yaml`:

```yaml
model_list:
  - model_name: mock-model
    litellm_params:
      model: openai/mock-model
      api_base: http://127.0.0.1:9099/v1
      api_key: sk-mock
general_settings:
  master_key: sk-bench-masterkey-0123456789abcdef
```

> Numbers vary with hardware; the **ratios** between the two gateways are the
> point. Measured on a single machine, back-to-back, warmed up.
