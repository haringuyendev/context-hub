// Preloaded into hub_exec scripts (javascript/typescript): defines globalThis.hub. Every call goes to the loopback SDK server of the running
// tool call (CTXHUB_SDK_URL, bearer CTXHUB_SDK_TOKEN), which does the work; a failure is a thrown Error with the server's Vietnamese message.
// hub.read and hub.search are synchronous: they run the request in a short child process of this same runtime (node and bun have no
// synchronous fetch). The token never appears in a message.
import { execFileSync } from "node:child_process";

const URL_ = process.env.CTXHUB_SDK_URL || "";
const TOKEN = process.env.CTXHUB_SDK_TOKEN || "";
const PROJECT = process.env.CTXHUB_SDK_PROJECT || process.cwd();
const SYNC_SOURCE = `const c=[];process.stdin.on("data",(d)=>c.push(d));process.stdin.on("end",async()=>{const r=JSON.parse(Buffer.concat(c).toString());try{const res=await fetch(r.url,{method:"POST",headers:{authorization:"Bearer "+r.token,"content-type":"application/json"},body:r.body});process.stdout.write(await res.text())}catch{process.stdout.write("")}})`;

const unwrap = (text) => {
  let answer;
  try { answer = JSON.parse(text); } catch { throw new Error("hub SDK không phản hồi"); }
  if (!answer || answer.ok !== true) throw new Error(typeof answer?.error === "string" ? answer.error : "hub SDK lỗi");
  return answer;
};
const body = (op, args) => JSON.stringify({ op, project: PROJECT, cwd: process.cwd(), args });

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
  let text = "";
  try {
    text = execFileSync(process.execPath, ["-e", SYNC_SOURCE], { input: JSON.stringify({ url: URL_ + "/call", token: TOKEN, body: body(op, args) }), encoding: "utf8", maxBuffer: 1 << 30, timeout: 60000, stdio: ["pipe", "pipe", "ignore"] });
  } catch {
    throw new Error("hub SDK không phản hồi");
  }
  return unwrap(text);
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
