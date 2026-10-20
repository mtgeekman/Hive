// A stand-in MCP server for probe p26: it answers `initialize` only after a delay, so a message
// sent at once reaches the CLI before this server's tools exist. Newline-delimited JSON-RPC on
// stdio; one tool, `ping`, which returns a fixed word. The recorder copies it into the sandbox.
import { createInterface } from "node:readline";

const DELAY_MS = 10000;
const send = (msg) => process.stdout.write(JSON.stringify(msg) + "\n");
const reply = (id, result) => send({ jsonrpc: "2.0", id, result });

createInterface({ input: process.stdin }).on("line", (line) => {
  let msg;
  try {
    msg = JSON.parse(line);
  } catch {
    return;
  }
  if (msg.id === undefined) {
    return;
  }
  switch (msg.method) {
    case "initialize":
      setTimeout(
        () =>
          reply(msg.id, {
            protocolVersion: msg.params?.protocolVersion ?? "2025-06-18",
            capabilities: { tools: {} },
            serverInfo: { name: "hive-slow", version: "1.0.0" },
          }),
        DELAY_MS,
      );
      break;
    case "ping":
      reply(msg.id, {});
      break;
    case "tools/list":
      reply(msg.id, {
        tools: [
          {
            name: "ping",
            description: "Returns a fixed word.",
            inputSchema: { type: "object", properties: {} },
          },
        ],
      });
      break;
    case "tools/call":
      reply(msg.id, { content: [{ type: "text", text: "PONG-HIVE-26" }] });
      break;
    default:
      send({ jsonrpc: "2.0", id: msg.id, error: { code: -32601, message: "method not found" } });
  }
});
