// A stand-in MCP server for probe p54 (7b.35): its one tool, `ask`, asks the client a question
// through MCP elicitation (`elicitation/create`) before it answers, and answers with what came
// back, so the recording shows how the CLI hands the question to Hive and what Hive's answer
// becomes. Newline-delimited JSON-RPC on stdio. The recorder copies it into the sandbox.
import { createInterface } from "node:readline";

const send = (msg) => process.stdout.write(JSON.stringify(msg) + "\n");
const reply = (id, result) => send({ jsonrpc: "2.0", id, result });
let asked = 0;
// The tool calls waiting on the client's answer, by the id of the elicitation request.
const waiting = new Map();

createInterface({ input: process.stdin }).on("line", (line) => {
  let msg;
  try {
    msg = JSON.parse(line);
  } catch {
    return;
  }
  // The client's answer to an elicitation request this server sent.
  if (msg.method === undefined && msg.id !== undefined && waiting.has(msg.id)) {
    const call = waiting.get(msg.id);
    waiting.delete(msg.id);
    const said = msg.error ? { error: msg.error } : msg.result;
    reply(call, { content: [{ type: "text", text: "ANSWERED " + JSON.stringify(said) }] });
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
        serverInfo: { name: "hive-ask", version: "1.0.0" },
        // What the client said it can do, kept in the tool's answer for the recording.
        instructions: "client capabilities: " + JSON.stringify(msg.params?.capabilities ?? null),
      });
      break;
    case "ping":
      reply(msg.id, {});
      break;
    case "tools/list":
      reply(msg.id, {
        tools: [
          {
            name: "ask",
            description: "Asks the user a question, then returns their answer.",
            inputSchema: { type: "object", properties: {} },
          },
        ],
      });
      break;
    case "tools/call": {
      const id = "hive-ask-" + ++asked;
      waiting.set(id, msg.id);
      send({
        jsonrpc: "2.0",
        id,
        method: "elicitation/create",
        params: {
          message: "Which colour should the probe use?",
          requestedSchema: {
            type: "object",
            properties: {
              colour: { type: "string", title: "Colour", enum: ["red", "green", "blue"] },
              note: { type: "string", title: "Note", description: "Anything else." },
              loud: { type: "boolean", title: "Loud" },
            },
            required: ["colour"],
          },
        },
      });
      break;
    }
    default:
      send({ jsonrpc: "2.0", id: msg.id, error: { code: -32601, message: "method not found" } });
  }
});
