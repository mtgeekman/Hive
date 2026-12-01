// A stand-in stdio MCP server for record-agy's probe a09 (7b.38): its one tool, `echo`, answers
// `ECHO <text>`, so the recording shows how `agy acp` starts a server a client names in
// session/new's mcpServers, asks permission for its tool, and reports the call and its output in
// its tool-call updates (1.5.19 added the output). Newline-delimited JSON-RPC on stdio. The
// recorder copies it into the sandbox.
import { createInterface } from "node:readline";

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
      reply(msg.id, {
        protocolVersion: msg.params?.protocolVersion ?? "2025-06-18",
        capabilities: { tools: {} },
        serverInfo: { name: "hive-echo", version: "1.0.0" },
      });
      break;
    case "ping":
      reply(msg.id, {});
      break;
    case "tools/list":
      reply(msg.id, {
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
      });
      break;
    case "tools/call":
      reply(msg.id, { content: [{ type: "text", text: "ECHO " + (msg.params?.arguments?.text ?? "") }] });
      break;
    default:
      send({ jsonrpc: "2.0", id: msg.id, error: { code: -32601, message: "no method " + msg.method } });
  }
});
