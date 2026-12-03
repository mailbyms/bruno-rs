// 验证「服务端数据不参与界面翻译」：
//   1) 响应头 `access-control-allow-methods: GET, POST, PUT, DELETE, ...` 的 DELETE 不能被翻成「删除」
//   2) 响应状态行保持 400 Bad Request，而不是「400 Bad 请求」
//   3) 状态行 / 响应头容器的 data-no-translate 生效（正例：普通按钮文案仍会翻译）
//
// 用法：node scripts/verify-no-translate-data.mjs   （需先 npm run build:app）
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import fs from 'node:fs';
import { spawn } from 'node:child_process';

const MOCK_PORT = Number(process.env.MOCK_PORT || 18093);
const CDP_PORT = Number(process.env.CDP_PORT || 9233);
const APP = path.resolve('target/release/bruno-rs.exe');
const workDir = path.join(os.tmpdir(), 'bruno-rs-no-translate');
const dataDir = path.join(workDir, 'data');
const userDataDir = path.join(workDir, 'webview2');
const collectionDir = path.join(workDir, 'collection');

const METHODS = 'GET, POST, PUT, DELETE, PATCH, OPTIONS';

const server = http.createServer((req, res) => {
  res.writeHead(400, {
    'content-type': 'application/json',
    'access-control-allow-methods': METHODS,
    'access-control-allow-origin': '*'
  });
  res.end(JSON.stringify({ ok: false }));
});
await new Promise((r) => server.listen(MOCK_PORT, '127.0.0.1', r));

fs.rmSync(workDir, { recursive: true, force: true });
fs.mkdirSync(dataDir, { recursive: true });
fs.mkdirSync(userDataDir, { recursive: true });
fs.mkdirSync(collectionDir, { recursive: true });
fs.writeFileSync(
  path.join(collectionDir, 'opencollection.yml'),
  ['opencollection: "1.0.0"', 'info:', '  name: NoTranslate', 'bundled: false', ''].join('\n')
);
fs.writeFileSync(
  path.join(collectionDir, 'methods.yml'),
  [
    'info:',
    '  name: Methods',
    '  type: http',
    '  seq: 1',
    'http:',
    '  method: GET',
    `  url: http://127.0.0.1:${MOCK_PORT}/methods`,
    'settings:',
    '  encodeUrl: true',
    '  timeout: 0',
    ''
  ].join('\n')
);

const app = spawn(APP, [], {
  detached: false,
  stdio: 'ignore',
  env: {
    ...process.env,
    BRUNO_RS_DATA_DIR: dataDir,
    WEBVIEW2_USER_DATA_FOLDER: userDataDir,
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${CDP_PORT}`,
    BRUNO_RS_ALLOW_MULTI: '1'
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
  const out = await call('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true });
  if (out.result?.exceptionDetails) throw new Error(JSON.stringify(out.result.exceptionDetails));
  return out.result?.result?.value;
};

const results = [];
const check = (name, ok, extra = '') => {
  results.push({ name, ok, extra });
  console.log(`${ok ? 'PASS' : 'FAIL'} ${name}${extra ? ` — ${extra}` : ''}`);
};

const clickSel = async (selector) => {
  const pos = await evaluate(`(() => {
    const el = document.querySelector(${JSON.stringify(selector)});
    if (!el) return null;
    const r = el.getBoundingClientRect();
    return { x: r.x + r.width / 2, y: r.y + r.height / 2 };
  })()`);
  if (!pos) throw new Error(`找不到元素 ${selector}`);
  await call('Input.dispatchMouseEvent', { type: 'mouseMoved', x: pos.x, y: pos.y, button: 'none', clickCount: 0 });
  await call('Input.dispatchMouseEvent', { type: 'mousePressed', x: pos.x, y: pos.y, button: 'left', buttons: 1, clickCount: 1 });
  await call('Input.dispatchMouseEvent', { type: 'mouseReleased', x: pos.x, y: pos.y, button: 'left', buttons: 0, clickCount: 1 });
};

const clickSend = async () => {
  const pos = await evaluate(`(() => {
    const b = [...document.querySelectorAll('button')].find((x) => ['Send', '发送'].includes(x.innerText.trim()));
    if (!b) return null;
    const r = b.getBoundingClientRect();
    return { x: r.x + r.width / 2, y: r.y + r.height / 2 };
  })()`);
  if (!pos) throw new Error('找不到 Send 按钮');
  await call('Input.dispatchMouseEvent', { type: 'mouseMoved', x: pos.x, y: pos.y, button: 'none', clickCount: 0 });
  await call('Input.dispatchMouseEvent', { type: 'mousePressed', x: pos.x, y: pos.y, button: 'left', buttons: 1, clickCount: 1 });
  await call('Input.dispatchMouseEvent', { type: 'mouseReleased', x: pos.x, y: pos.y, button: 'left', buttons: 0, clickCount: 1 });
};

// 等首帧
await evaluate(`(async () => {
  for (let i = 0; i < 120; i++) {
    if (document.querySelector('[data-testid="app-titlebar"]')) return true;
    await new Promise((r) => setTimeout(r, 100));
  }
  return false;
})()`);
await sleep(500);
await evaluate(`window.__TAURI_INTERNALS__.invoke('open_collection', { pathname: ${JSON.stringify(collectionDir.replace(/\\/g, '/'))} })`);

// 等集合树出现 Methods 行
let found = false;
for (let i = 0; i < 60; i++) {
  found = Boolean(
    await evaluate(`Boolean([...document.querySelectorAll('[data-sidebar-row]')].find((e) => /Methods/.test(e.innerText)))`)
  );
  if (found) break;
  await sleep(300);
}
check('集合树加载出请求行', found);

// 点开请求，发送
const rowPos = await evaluate(`(() => {
  const row = [...document.querySelectorAll('[data-sidebar-row]')].find((e) => /Methods/.test(e.innerText));
  if (!row) return null;
  const r = row.getBoundingClientRect();
  return { x: r.x + 120, y: r.y + r.height / 2 };
})()`);
if (rowPos) {
  await call('Input.dispatchMouseEvent', { type: 'mouseMoved', x: rowPos.x, y: rowPos.y, button: 'none', clickCount: 0 });
  await call('Input.dispatchMouseEvent', { type: 'mousePressed', x: rowPos.x, y: rowPos.y, button: 'left', buttons: 1, clickCount: 1 });
  await call('Input.dispatchMouseEvent', { type: 'mouseReleased', x: rowPos.x, y: rowPos.y, button: 'left', buttons: 0, clickCount: 1 });
}
for (let i = 0; i < 40; i++) {
  const hasSend = await evaluate(
    `Boolean([...document.querySelectorAll('button')].find((x) => ['Send', '发送'].includes(x.innerText.trim())))`
  );
  if (hasSend) break;
  await sleep(250);
}
await clickSend();

// 等响应到达（状态行出现），再切到响应面板的「响应头」标签
// 注意：请求面板也有同名 key 的标签（请求头），必须限定在响应面板容器内取
for (let i = 0; i < 60; i++) {
  const status = String(
    (await evaluate(`document.querySelector('[data-testid="response-status-code"]')?.innerText`)) || ''
  );
  if (/400/.test(status)) break;
  await sleep(300);
}
// ResponsiveTabs 要量过宽度才渲染标签，状态行出现后仍可能再晚一拍。
let headerTabPos = null;
for (let i = 0; i < 40 && !headerTabPos; i++) {
  headerTabPos = await evaluate(`(() => {
    const content = document.querySelector('[data-testid="response-tab-content"]');
    const pane = content?.closest('.response-pane-content')?.parentElement;
    const el = pane?.querySelector('[data-testid="responsive-tab-headers"]');
    if (!el) return null;
    const r = el.getBoundingClientRect();
    if (!r.width) return null;
    return { x: r.x + r.width / 2, y: r.y + r.height / 2 };
  })()`);
  if (!headerTabPos) await sleep(250);
}
if (!headerTabPos) {
  // 窄窗口下响应面板会把 Headers 收进「更多」菜单；菜单项 id 仍是 headers
  const opened = await evaluate(`(() => {
    const content = document.querySelector('[data-testid="response-tab-content"]');
    const pane = content?.closest('.response-pane-content')?.parentElement;
    const el = pane?.querySelector('[data-testid="responsive-tabs-more"]');
    if (!el) return false;
    el.click();
    return true;
  })()`);
  if (!opened) throw new Error('找不到响应面板的「响应头」标签');
  await sleep(300);
  const picked = await evaluate(`(() => {
    const el = document.querySelector('[data-testid="menu-dropdown-headers"]');
    if (!el) return false;
    el.click();
    return true;
  })()`);
  if (!picked) throw new Error('响应面板「更多」菜单里找不到 Headers');
} else {
  await call('Input.dispatchMouseEvent', { type: 'mouseMoved', x: headerTabPos.x, y: headerTabPos.y, button: 'none', clickCount: 0 });
  await call('Input.dispatchMouseEvent', { type: 'mousePressed', x: headerTabPos.x, y: headerTabPos.y, button: 'left', buttons: 1, clickCount: 1 });
  await call('Input.dispatchMouseEvent', { type: 'mouseReleased', x: headerTabPos.x, y: headerTabPos.y, button: 'left', buttons: 0, clickCount: 1 });
}
await sleep(500);

if (process.env.VERBOSE) {
  console.log(
    'DEBUG tabs:',
    await evaluate(`JSON.stringify({
      tabs: [...document.querySelectorAll('[data-testid^="responsive-tab-"]')].map((e) => e.innerText.trim()),
      active: document.querySelector('.tabs .tab.active')?.innerText?.trim(),
      pane: document.querySelector('[data-testid="response-tab-content"]')?.innerText?.slice(0, 120)
    })`)
  );
}

// 等响应头出现
let headerValues = [];
for (let i = 0; i < 60; i++) {
  const raw = await evaluate(
    `JSON.stringify([...document.querySelectorAll('[data-testid="response-header-value"]')].map((e) => e.innerText))`
  );
  headerValues = JSON.parse(raw || '[]');
  if (headerValues.length) break;
  await sleep(300);
}

const statusLine = String(
  (await evaluate(`document.querySelector('[data-testid="response-status-code"]')?.innerText`)) || ''
);
check('响应头已渲染', headerValues.length > 0, headerValues.slice(0, 3).join(' / '));
check(
  'access-control-allow-methods 原样保留',
  headerValues.includes(METHODS),
  headerValues.find((v) => /METHODS|GET|POST/.test(v)) || '(未找到)'
);
check('状态行未被翻译（400 Bad Request）', /^400\s+Bad Request/.test(statusLine.trim()), statusLine.trim());

// DOM 层面：新插入的节点也要遵守同一规则（MutationObserver 路径）
const dom = await evaluate(`(async () => {
  const host = document.createElement('div');
  host.id = 'no-translate-probe';
  host.innerHTML = '<span id="p1">GET, POST, PUT, DELETE</span>'
    + '<table><tbody id="p2" data-no-translate><tr><td>Delete</td></tr></tbody></table>'
    + '<span id="p3">Delete</span>';
  document.body.appendChild(host);
  await new Promise((r) => setTimeout(r, 400));
  const out = {
    methods: document.getElementById('p1').innerText,
    skipped: document.getElementById('p2').innerText,
    control: document.getElementById('p3').innerText
  };
  host.remove();
  return out;
})()`);
check('光标节点里的方法列表不翻译', dom.methods === 'GET, POST, PUT, DELETE', dom.methods);
check('data-no-translate 内的文案不翻译', dom.skipped === 'Delete', dom.skipped);
check('对照组：普通文案仍然翻译', dom.control === '删除', dom.control);

const failed = results.filter((r) => !r.ok);
console.log(`\n${results.length - failed.length}/${results.length} 通过`);
try {
  app.kill();
} catch {
  // ignore
}
server.close();
ws.close();
process.exit(failed.length ? 1 : 0);
