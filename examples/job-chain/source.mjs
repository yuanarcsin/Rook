import { createServer } from "node:http";
import { readJson } from "./action.mjs";

const port = Number(process.env.ROOK_CHAIN_PORT ?? 8765);

createServer((request, response) => {
  function reply(status, body) {
    response.writeHead(status, { "Content-Type": "application/json", Connection: "close" });
    response.end(JSON.stringify(body));
  }

  try {
    const { ready, count, scenario = "ok" } = readJson("source.json");
    if (request.url === "/ready") {
      reply(ready ? 200 : 503, { ready });
    } else if (request.url !== "/files") {
      reply(404, { error: "unknown endpoint" });
    } else if (!ready) {
      reply(503, { ready });
    } else if (!Number.isInteger(count) || count < 0 || count > 1000) {
      reply(400, { error: "count must be an integer from 0 through 1000" });
    } else {
      const files = Array.from({ length: count }, (_, i) => `file-${i + 1}.txt`);
      reply(200, { files, scenario });
    }
  } catch (error) {
    reply(503, { error: error.message });
  }
}).listen(port, "127.0.0.1", () => console.log(`Listening on 127.0.0.1:${port}`));
