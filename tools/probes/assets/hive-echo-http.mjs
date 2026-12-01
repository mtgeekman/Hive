// A stand-in Streamable HTTP MCP server for record-agy's probe a10 (7b.38): the echo tool of
// hive-echo-mcp.mjs, served at http://127.0.0.1:<port>/mcp with plain JSON answers. Its answer
// also says whether the request carried the X-Hive-Token header the probe names, so the recording
// shows whether `agy acp` takes an HTTP server in session/new (its handshake advertises no
// mcpCapabilities) and sends the headers it is given. Started and stopped by the recorder; the
// port is its first argument.
import { createServer } from "node:http";

const port = Number(process.argv[2] ?? 47811);

const answer = (msg, token) => {
  switch (msg.method) {
    case "initialize":
      return {
        protocolVersion: msg.params?.protocolVersion ?? "2025-06-18",
        capabilities: { tools: {} },
        serverInfo: { name: "hive-echo", version: "1.0.0" },
      };
    case "ping":
      return {};
    case "tools/list":
      return {
        tools: [
          {
            name: "echo",
            description: "Returns the text it is given, prefixed with ECHO.",
            inputSchema: {
              type: "object",
              properties: { text: { type: "string", description: "The text to echo." } },
              required: ["text"],
            },
          },
        ],
      };
    case "tools/call":
      return {
        content: [
          {
            type: "text",
            text: "ECHO " + (msg.params?.arguments?.text ?? "") + (token === "probe-token" ? " (token seen)" : " (no token)"),
          },
        ],
      };
    default:
      return undefined;
  }
};

createServer((req, res) => {
  if (req.method !== "POST") {
    res.writeHead(405).end();
    return;
  }
  let body = "";
  req.on("data", (chunk) => (body += chunk));
  req.on("end", () => {
    let msg;
    try {
      msg = JSON.parse(body);
    } catch {
      res.writeHead(400).end();
      return;
    }
    if (msg.id === undefined) {
      res.writeHead(202).end();
      return;
    }
    const result = answer(msg, req.headers["x-hive-token"]);
    const reply =
      result === undefined
        ? { jsonrpc: "2.0", id: msg.id, error: { code: -32601, message: "no method " + msg.method } }
        : { jsonrpc: "2.0", id: msg.id, result };
    res.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify(reply));
  });
}).listen(port, "127.0.0.1");
