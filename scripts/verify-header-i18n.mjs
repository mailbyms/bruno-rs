// 请求头面板界面文案中文化回归：
//   - 底部按钮 Show/Hide Additional Headers（带数量）要翻译
//   - 分组标题 Inherited & Runtime Headers / Request Headers 要翻译，
//     且不能拼出「Inherited & 运行时长请求头」「请求请求头 (0)」这种逐词病句
//
// 用法：node scripts/verify-header-i18n.mjs   （需先 npm run build:app）
import os from 'node:os';
import path from 'node:path';
import fs from 'node:fs';
import { spawn } from 'node:child_process';

const CDP_PORT = Number(process.env.CDP_PORT || 9234);
const APP = path.resolve('target/release/bruno-rs.exe');
const workDir = path.join(os.tmpdir(), 'bruno-rs-header-i18n');
const dataDir = path.join(workDir, 'data');
const userDataDir = path.join(workDir, 'webview2');
const collectionDir = path.join(workDir, 'collection');

fs.rmSync(workDir, { recursive: true, force: true });
fs.mkdirSync(dataDir, { recursive: true });
fs.mkdirSync(userDataDir, { recursive: true });
fs.mkdirSync(collectionDir, { recursive: true });
fs.writeFileSync(
  path.join(collectionDir, 'opencollection.yml'),
  ['opencollection: "1.0.0"', 'info:', '  name: HeaderI18n', 'bundled: false', ''].join('\n')
);
fs.writeFileSync(
  path.join(collectionDir, 'demo.yml'),
  [
    'info:',
    '  name: Demo',
    '  type: http',
    '  seq: 1',
    'http:',
    '  method: GET',
    '  url: http://127.0.0.1:9/demo',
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

const clickPoint = async (pos) => {
  await call('Input.dispatchMouseEvent', { type: 'mouseMoved', x: pos.x, y: pos.y, button: 'none', clickCount: 0 });
  await call('Input.dispatchMouseEvent', { type: 'mousePressed', x: pos.x, y: pos.y, button: 'left', buttons: 1, clickCount: 1 });
  await call('Input.dispatchMouseEvent', { type: 'mouseReleased', x: pos.x, y: pos.y, button: 'left', buttons: 0, clickCount: 1 });
};
const posOf = (selector) =>
  evaluate(`(() => {
    const el = document.querySelector(${JSON.stringify(selector)});
    if (!el) return null;
    const r = el.getBoundingClientRect();
    return { x: r.x + r.width / 2, y: r.y + r.height / 2 };
  })()`);

// 等首帧
await evaluate(`(async () => {
  for (let i = 0; i < 120; i++) {
    if (document.querySelector('[data-testid="app-titlebar"]')) return true;
    await new Promise((r) => setTimeout(r, 100));
  }
  return false;
})()`);
await sleep(500);
await evaluate(
  `window.__TAURI_INTERNALS__.invoke('open_collection', { pathname: ${JSON.stringify(
    collectionDir.replace(/\\/g, '/')
  )} })`
);

let rowPos = null;
for (let i = 0; i < 60; i++) {
  rowPos = await evaluate(`(() => {
    const row = [...document.querySelectorAll('[data-sidebar-row]')].find((e) => /Demo/.test(e.innerText));
    if (!row) return null;
    const r = row.getBoundingClientRect();
    return { x: r.x + 120, y: r.y + r.height / 2 };
  })()`);
  if (rowPos) break;
  await sleep(300);
}
check('集合树加载出请求行', Boolean(rowPos));
if (rowPos) await clickPoint(rowPos);

// 切到请求面板的「请求头」标签
let tabPos = null;
for (let i = 0; i < 40; i++) {
  tabPos = await posOf('[data-testid="responsive-tab-headers"]');
  if (tabPos) break;
  await sleep(250);
}
check('请求面板出现「请求头」标签', Boolean(tabPos));
if (tabPos) await clickPoint(tabPos);

// 等底部开关出现
let toggleText = '';
for (let i = 0; i < 40; i++) {
  toggleText = String(
    (await evaluate(`document.querySelector('[data-testid="toggle-inherited-headers"]')?.innerText`)) || ''
  ).trim();
  if (toggleText) break;
  await sleep(250);
}
check('「显示额外请求头」按钮已翻译', /^显示额外请求头 \(\d+\)$/.test(toggleText), toggleText);

// 展开继承 & 运行时请求头
// 切 tab 后表格会重排一次，按钮位置在重排前后不同；先等表格尺寸连续两次一致再点，
// 否则真实鼠标会按在旧坐标上（表现为「点了没反应」）。
const waitStable = async (selector, tries = 30) => {
  let last = null;
  for (let i = 0; i < tries; i++) {
    const now = await evaluate(`(() => {
      const el = document.querySelector(${JSON.stringify(selector)});
      if (!el) return null;
      const r = el.getBoundingClientRect();
      return [r.x, r.y, r.width, r.height].join(',');
    })()`);
    if (now && now === last) return true;
    last = now;
    await sleep(200);
  }
  return false;
};

const readSections = () =>
  evaluate(
    `(async () => {
      const found = new Map();
      const collect = () => {
        for (const e of document.querySelectorAll('[data-testid$="-headers-section-toggle"]')) {
          found.set(e.dataset.testid, e.innerText.replace(/\\s+/g, ' ').trim());
        }
      };
      collect();
      const table = document.querySelector('[data-testid="request-headers-table"]');
      const scrollers = [];
      for (let node = table; node; node = node.parentElement) {
        if (node.scrollHeight > node.clientHeight + 4) scrollers.push(node);
      }
      for (const el of scrollers) {
        const max = el.scrollHeight - el.clientHeight;
        const step = Math.max(120, Math.floor(el.clientHeight / 2));
        for (let y = 0; y <= max; y += step) {
          el.scrollTop = y;
          await new Promise((r) => setTimeout(r, 60));
          collect();
        }
        el.scrollTop = max;
        await new Promise((r) => setTimeout(r, 80));
        collect();
        el.scrollTop = 0;
      }
      return JSON.stringify([...found.values()]);
    })()`
  ).then((raw) => JSON.parse(raw || '[]'));

let sectionTexts = [];
for (let attempt = 0; attempt < 3 && !sectionTexts.length; attempt++) {
  await waitStable('[data-testid="request-headers-table"]');
  const togglePos = await posOf('[data-testid="toggle-inherited-headers"]');
  if (!togglePos) break;
  await clickPoint(togglePos);
  for (let i = 0; i < 12; i++) {
    await sleep(250);
    sectionTexts = await readSections();
    // 两个分组是先后渲染出来的：只看到一个就继续等，别把「请求头 (0)」误判成缺失
    if (sectionTexts.length >= 2) break;
  }
}
const inherited = sectionTexts.find((t) => /继承/.test(t)) || sectionTexts[0] || '';
const own = sectionTexts.find((t) => /^请求头 \(/.test(t)) || sectionTexts[1] || '';
check('「继承与运行时请求头」已翻译', /^继承与运行时请求头 \(\d+\)$/.test(inherited), inherited);
check('「请求头 (0)」不再出现「请求请求头」', /^请求头 \(\d+\)$/.test(own), own);

const hideText = String(
  (await evaluate(`document.querySelector('[data-testid="toggle-inherited-headers"]')?.innerText`)) || ''
).trim();
check('「隐藏额外请求头」按钮已翻译', /^隐藏额外请求头$/.test(hideText), hideText);

// 整块面板不应残留这些英文短语
const panelText = String(
  (await evaluate(`document.querySelector('[data-testid="request-headers-table"]')?.innerText`)) || ''
);
const leftovers = [
  'Additional Headers',
  'Inherited &',
  'Runtime Headers',
  'Request Headers'
].filter((t) => panelText.includes(t));
check('表格区域内无残留英文短语', leftovers.length === 0, leftovers.join(', ') || '无');

const failed = results.filter((r) => !r.ok);
console.log(`\n${results.length - failed.length}/${results.length} 通过`);
try {
  app.kill();
} catch {
  // ignore
}
ws.close();
process.exit(failed.length ? 1 : 0);
