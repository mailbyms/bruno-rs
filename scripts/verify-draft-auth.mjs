// 验证「前端未保存的编辑（draft）里的认证能真正发出去」。
//
// 复现路径：Bruno 前端把编辑写在 item.draft.request 里，用户不保存就发送。
// 后端如果只读 item.request，会在界面上显示 Bearer、实际请求却不带 Authorization。
// 这里绕过 UI，直接按前端真实形状调 IPC（item 带 draft），并用本地回显服务器确认服务端收到头。
//
// 用法：node scripts/verify-draft-auth.mjs   （需先 npm run build:app）
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import fs from 'node:fs';
import { spawn } from 'node:child_process';

const PORT = Number(process.env.MOCK_PORT || 18190);
const CDP_PORT = Number(process.env.CDP_PORT || 9339);
const APP = path.resolve('target/release/bruno-rs.exe');
const workDir = path.join(os.tmpdir(), 'bruno-rs-draft-auth');
const dataDir = path.join(workDir, 'data');
const userDataDir = path.join(workDir, 'webview2');

fs.rmSync(workDir, { recursive: true, force: true });
fs.mkdirSync(dataDir, { recursive: true });
fs.mkdirSync(userDataDir, { recursive: true });

const seen = [];
const server = http.createServer((req, res) => {
  seen.push({ url: req.url, headers: req.headers });
  res.writeHead(200, { 'content-type': 'application/json' });
  res.end(JSON.stringify({ ok: true, headers: req.headers }));
});
await new Promise((r) => server.listen(PORT, '127.0.0.1', r));
const target = `http://127.0.0.1:${PORT}/echo`;

const app = spawn(APP, [], {
  detached: false,
  stdio: 'ignore',
  env: {
    ...process.env,
    BRUNO_RS_DATA_DIR: dataDir,
    WEBVIEW2_USER_DATA_FOLDER: userDataDir,
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${CDP_PORT}`
  }
});

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const waitForTarget = async () => {
  for (let i = 0; i < 120; i++) {
    try {
      const list = await (await fetch(`http://127.0.0.1:${CDP_PORT}/json/list`)).json();
      const page = list.find((x) => x.type === 'page' && x.webSocketDebuggerUrl);
      if (page) return page;
    } catch {
      // WebView2 还没起来
    }
    await sleep(500);
  }
  throw new Error('CDP 目标未就绪');
};

const page = await waitForTarget();
const ws = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((r) => (ws.onopen = r));
let seq = 0;
const pending = new Map();
ws.onmessage = (event) => {
  const msg = JSON.parse(event.data);
  if (msg.id && pending.has(msg.id)) {
    pending.get(msg.id)(msg);
    pending.delete(msg.id);
  }
};
const call = (method, params = {}) =>
  new Promise((resolve) => {
    const id = ++seq;
    pending.set(id, resolve);
    ws.send(JSON.stringify({ id, method, params }));
  });

const evaluate = async (expression) => {
  const out = await call('Runtime.evaluate', {
    expression,
    awaitPromise: true,
    returnByValue: true
  });
  if (out.result?.exceptionDetails) {
    throw new Error(JSON.stringify(out.result.exceptionDetails));
  }
  return out.result?.result?.value;
};

await evaluate(`(async () => {
  // 等前端把 IPC 桥装好（invoke 一定先可用，这里只等一小会儿）
  for (let i = 0; i < 60 && !window.__TAURI_INTERNALS__; i++) {
    await new Promise((r) => setTimeout(r, 100));
  }
  return !!window.__TAURI_INTERNALS__;
})()`);

const baseRequest = {
  method: 'GET',
  url: target,
  headers: [],
  body: { mode: 'none' },
  auth: { mode: 'none' }
};

const run = async (label, draftAuth, headerName, headerValue) => {
  const item = {
    uid: `draft-${label}`,
    name: label,
    type: 'http-request',
    request: { ...baseRequest, auth: { mode: 'none' } },
    draft: { request: { ...baseRequest, auth: draftAuth } }
  };
  const collection = {
    pathname: path.join(workDir, 'collection').replace(/\\/g, '/'),
    root: { request: { auth: { mode: 'none' } } },
    items: []
  };
  const before = seen.length;
  const response = await evaluate(
    `window.__TAURI_INTERNALS__.invoke('send_http_request', ${JSON.stringify({
      input: { item, collection, environment: null, variables: null }
    })})`
  );
  const received = seen[before] || { headers: {} };
  const sentHeaders = (response?.requestSent?.headers || []).map((h) => `${h.name}: ${h.value}`);
  const ok =
    response?.status === 200 &&
    received.headers[headerName.toLowerCase()] === headerValue &&
    sentHeaders.some((h) => h.toLowerCase() === `${headerName}: ${headerValue}`.toLowerCase());
  console.log(
    `${ok ? 'PASS' : 'FAIL'} ${label}: status=${response?.status} server=${received.headers[headerName.toLowerCase()]} requestSent=[${sentHeaders.join(', ')}]`
  );
  return ok;
};

let pass = true;
pass =
  (await run('bearer', { mode: 'bearer', bearer: { token: 'draft-token' } }, 'authorization', 'Bearer draft-token')) && pass;
pass =
  (await run(
    'basic',
    { mode: 'basic', basic: { username: 'u', password: 'p' } },
    'authorization',
    `Basic ${Buffer.from('u:p').toString('base64')}`
  )) && pass;
pass =
  (await run(
    'apikey',
    { mode: 'apikey', apikey: { key: 'x-api-key', value: 'k1', placement: 'header' } },
    'x-api-key',
    'k1'
  )) && pass;

// 继承 + draft：集合根认证只在 draft 里
{
  const item = {
    uid: 'draft-inherit',
    name: 'inherit',
    type: 'http-request',
    request: { ...baseRequest, auth: { mode: 'inherit' } }
  };
  const collection = {
    pathname: path.join(workDir, 'collection').replace(/\\/g, '/'),
    root: { request: { auth: { mode: 'none' } } },
    draft: { root: { request: { auth: { mode: 'bearer', bearer: { token: 'root-draft' } } } } },
    items: [{ uid: 'draft-inherit', type: 'http-request' }]
  };
  const before = seen.length;
  const response = await evaluate(
    `window.__TAURI_INTERNALS__.invoke('send_http_request', ${JSON.stringify({
      input: { item, collection, environment: null, variables: null }
    })})`
  );
  const got = (seen[before] || { headers: {} }).headers.authorization;
  const ok = got === 'Bearer root-draft';
  console.log(`${ok ? 'PASS' : 'FAIL'} 集合根 draft 认证被 inherit 继承: ${got}`);
  pass = ok && pass;
}

server.close();
ws.close();
try {
  app.kill();
} catch {
  // ignore
}
console.log(pass ? 'ALL PASS' : 'SOME FAILED');
process.exit(pass ? 0 : 1);
