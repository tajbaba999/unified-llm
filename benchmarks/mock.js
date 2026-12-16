// Instant OpenAI-compatible upstream. Both gateways point here so we measure
// gateway overhead, not provider latency.
const http = require("http");
const PORT = process.env.PORT || 9099;

const completion = JSON.stringify({
  id: "chatcmpl-mock",
  object: "chat.completion",
  created: 1700000000,
  model: "mock-model",
  choices: [{ index: 0, message: { role: "assistant", content: "Hello from mock." }, finish_reason: "stop" }],
  usage: { prompt_tokens: 10, completion_tokens: 5, total_tokens: 15 },
});
const models = JSON.stringify({
  object: "list",
  data: [{ id: "mock-model", object: "model", created: 1700000000, owned_by: "mock" }],
});

http.createServer((req, res) => {
  if (req.method === "GET" && req.url.includes("/models")) {
    res.writeHead(200, { "Content-Type": "application/json" });
    return res.end(models);
  }
  req.on("data", () => {});
  req.on("end", () => {
    res.writeHead(200, { "Content-Type": "application/json" });
    res.end(completion);
  });
}).listen(PORT, () => console.log(`mock upstream on :${PORT}`));
