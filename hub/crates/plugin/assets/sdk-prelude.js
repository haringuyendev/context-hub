// Preloaded into hub_exec scripts (javascript/typescript): defines globalThis.hub. Every call goes to the loopback SDK server of the running
// tool call (CTXHUB_SDK_URL, bearer CTXHUB_SDK_TOKEN), which does the work and knows the project and cwd (the script cannot name others);
// a failure is a thrown Error with the server's Vietnamese message. The token never appears in a message.
// hub.read and hub.search are synchronous: one worker thread (created on first use, unref'd) does the fetch while this thread blocks on
// Atomics.wait over a SharedArrayBuffer; the reply comes back through the buffer in chunks. Works the same in bun and node.
import { Worker } from "node:worker_threads";

const URL_ = process.env.CTXHUB_SDK_URL || "";
const TOKEN = process.env.CTXHUB_SDK_TOKEN || "";
const CHUNK = 1 << 20;
const WAIT_MS = 60000;
const WORKER_SOURCE = `const { parentPort } = require("node:worker_threads");
parentPort.on("message", async (m) => {
  const h = new Int32Array(m.sab, 0, 4);
  const data = new Uint8Array(m.sab, 16);
  let bytes;
  try {
    const res = await fetch(m.url, { method: "POST", headers: { authorization: "Bearer " + m.token, "content-type": "application/json" }, body: m.body });
    bytes = Buffer.from(await res.arrayBuffer());
  } catch { bytes = Buffer.alloc(0); }
  let off = 0;
  for (;;) {
    const n = Math.min(data.length, bytes.length - off);
    data.set(bytes.subarray(off, off + n), 0);
    off += n;
    h[1] = n;
    h[2] = off >= bytes.length ? 1 : 0;
    Atomics.store(h, 0, 1);
    Atomics.notify(h, 0);
    if (h[2]) break;
    Atomics.wait(h, 0, 1);
  }
});`;

let worker = null;
let sab = null;

const unwrap = (text) => {
  let answer;
  try { answer = JSON.parse(text); } catch { throw new Error("hub SDK không phản hồi"); }
  if (!answer || answer.ok !== true) throw new Error(typeof answer?.error === "string" ? answer.error : "hub SDK lỗi");
  return answer;
};
const body = (op, args) => JSON.stringify({ op, args });

async function call(op, args) {
  let text;
  try {
    const res = await fetch(URL_ + "/call", { method: "POST", headers: { authorization: "Bearer " + TOKEN, "content-type": "application/json" }, body: body(op, args) });
    text = await res.text();
  } catch {
    throw new Error("hub SDK không phản hồi");
  }
  return unwrap(text);
}

function callSync(op, args) {
  if (!worker) {
    sab = new SharedArrayBuffer(16 + CHUNK);
    worker = new Worker(WORKER_SOURCE, { eval: true });
    worker.unref();
  }
  const h = new Int32Array(sab, 0, 4);
  const data = new Uint8Array(sab, 16);
  Atomics.store(h, 0, 0);
  worker.postMessage({ sab, url: URL_ + "/call", token: TOKEN, body: body(op, args) });
  const parts = [];
  for (;;) {
    if (Atomics.wait(h, 0, 0, WAIT_MS) === "timed-out") {
      worker.terminate();
      worker = null;
      throw new Error("hub SDK không phản hồi");
    }
    parts.push(Buffer.from(data.subarray(0, h[1])));
    if (h[2]) break;
    Atomics.store(h, 0, 0);
    Atomics.notify(h, 0);
  }
  return unwrap(Buffer.concat(parts).toString());
}

globalThis.hub = {
  find: async (q) => (await call("find", { q })).value,
  symbol: async (name) => (await call("symbol", { q: name })).value,
  impact: async (name) => (await call("impact", { q: name })).value,
  search: (q, opts) => callSync("search", { q, id: opts?.id }).value,
  read: (path, opts) => callSync("read", { path, offset: opts?.offset, limit: opts?.limit }).value,
  fetch: async (url) => (await call("fetch", { url })).value,
  async save(name, value) {
    let json;
    try { json = JSON.stringify(value); } catch { throw new Error("giá trị không chuyển được sang JSON"); }
    if (json === undefined) throw new Error("giá trị không chuyển được sang JSON");
    return (await call("save", { name, json })).value;
  },
  async load(name) {
    const r = await call("load", { name });
    return r.found ? r.value : undefined;
  },
  list: async () => (await call("list", {})).value,
};
