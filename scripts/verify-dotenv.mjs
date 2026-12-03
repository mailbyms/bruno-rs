// 验证 8 个 `.env` 编辑通道（集合级 + 工作区级）端到端：
//   - ship 映射 → Tauri command → 磁盘文件 → main:dotenv-file-update → Redux
//   - `.env` 覆盖 `.env.local`，删除推 exists:false，路径穿越被拒绝
//   - {{process.env.X}} 的值进入前端 processEnvVariables（核心插值另由单测覆盖）
//
// 用法：node scripts/verify-dotenv.mjs   （需先 npm run build:app）
import os from 'node:os';
import path from 'node:path';
import fs from 'node:fs';
import { spawn } from 'node:child_process';

const CDP_PORT = Number(process.env.CDP_PORT || 9246);
const APP = path.resolve('target/release/bruno-rs.exe');
const workDir = path.join(os.tmpdir(), 'bruno-rs-dotenv-verify');
const dataDir = path.join(workDir, 'data');
const webviewDir = path.join(workDir, 'webview2');
const workspaceDir = path.join(workDir, 'workspace');
const collectionDir = path.join(workspaceDir, 'collections', 'Demo');
const outsideFile = path.join(workDir, 'outside.env');

fs.rmSync(workDir, { recursive: true, force: true });
[dataDir, webviewDir, collectionDir].forEach((d) => fs.mkdirSync(d, { recursive: true }));
fs.writeFileSync(path.join(workspaceDir, 'workspace.yml'), 'info:\n  name: Dotenv WS\n');
fs.writeFileSync(
  path.join(collectionDir, 'opencollection.yml'),
  'opencollection: "1.0.0"\ninfo:\n  name: Demo\nbundled: false\n'
);
fs.writeFileSync(
  path.join(collectionDir, 'ping.yml'),
  ['info:', '  name: Ping', '  type: http', '  seq: 1', 'http:', '  method: GET', '  url: http://127.0.0.1:9/ping', ''].join('\n')
);

const app = spawn(APP, [], {
  detached: false,
  stdio: 'ignore',
  env: {
    ...process.env,
    BRUNO_RS_DATA_DIR: dataDir,
    WEBVIEW2_USER_DATA_FOLDER: webviewDir,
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
    } catch {}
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
  if (out.result?.exceptionDetails) {
    throw new Error(out.result.exceptionDetails.exception?.description || JSON.stringify(out.result.exceptionDetails));
  }
  return out.result?.result?.value;
};

const results = [];
const check = (name, ok, extra = '') => {
  results.push({ name, ok });
  console.log(`${ok ? 'PASS' : 'FAIL'} ${name}${extra ? ` — ${extra}` : ''}`);
};

await evaluate(`(async () => {
  for (let i = 0; i < 120; i++) {
    if (document.querySelector('[data-testid="app-titlebar"]')) return true;
    await new Promise((r) => setTimeout(r, 100));
  }
  return false;
})()`);
await sleep(400);

// 通过 shim 调用，顺带验证 COMMAND_MAP 映射；事件录像用于断言推送形状与桥接。
await evaluate(`(() => {
  window.__DOTENV_EVENTS__ = [];
  window.ipcRenderer.on('main:dotenv-file-update', (v) => window.__DOTENV_EVENTS__.push(v));
  return true;
})()`);

const invoke = (cmd, ...args) =>
  evaluate(
    `window.ipcRenderer.invoke(${JSON.stringify(cmd)}, ...${JSON.stringify(args)}).catch((e) => ({ __error: String(e) }))`
  );
const slash = (p) => p.replace(/\\/g, '/');
const events = () => evaluate(`JSON.stringify(window.__DOTENV_EVENTS__)`).then(JSON.parse);
const lastEvent = (list, predicate) => [...list].reverse().find(predicate);

const storeSlice = () =>
  evaluate(`(() => {
    const host = document.querySelector('#root') || document.body;
    const key = Object.keys(host).find((k) => k.startsWith('__reactContainer$'));
    let store = null; const seen = new Set();
    const walk = (f) => {
      if (!f || seen.has(f) || store) return;
      seen.add(f);
      const p = f.memoizedProps;
      const c = p?.store || p?.value?.store || (p?.value?.getState ? p.value : null);
      if (c && typeof c.getState === 'function') {
        const st = c.getState();
        if (st && st.collections && st.tabs && st.workspaces) store = c;
      }
      walk(f.child); walk(f.sibling);
    };
    walk(key ? host[key] : null);
    if (!store) return null;
    const st = store.getState();
    return JSON.stringify({
      collections: st.collections.collections.map((c) => ({
        pathname: c.pathname, uid: c.uid,
        dotEnvFiles: c.dotEnvFiles || [], processEnvVariables: c.processEnvVariables || {}
      })),
      workspaces: st.workspaces.workspaces.map((w) => ({
        uid: w.uid, pathname: w.pathname,
        dotEnvFiles: w.dotEnvFiles || [], processEnvVariables: w.processEnvVariables || {}
      }))
    });
  })()`).then((raw) => (raw ? JSON.parse(raw) : null));

// ---------------------------------------------------------------- 集合级
const opened = await invoke('renderer:open-collection', slash(collectionDir));
await sleep(800);
check('集合可打开', Boolean(opened?.uid), JSON.stringify(opened));

const created = await invoke('renderer:create-dotenv-file', slash(collectionDir), '.env');
check('create-dotenv-file 成功', !created?.__error, created?.__error || '');
check('.env 已落盘', fs.existsSync(path.join(collectionDir, '.env')));
let list = await events();
check(
  '创建推 collection 事件',
  Boolean(lastEvent(list, (e) => e.type === 'collection' && e.filename === '.env' && e.exists === true)),
  `events=${list.length}`
);
const bridged = await evaluate(`(window.__EVLOG__ || []).filter((e) => e.event === 'main:dotenv-file-update').length`);
check('shim 桥接 dotenv 事件', bridged > 0, `bridged=${bridged}`);

const rawContent = 'TOKEN=abc\nMULTI="a\\nb"\n';
const savedRaw = await invoke('renderer:save-dotenv-raw', slash(collectionDir), rawContent, '.env');
check('save-dotenv-raw 成功', !savedRaw?.__error, savedRaw?.__error || '');
check('raw 内容写入磁盘', fs.readFileSync(path.join(collectionDir, '.env'), 'utf8').includes('TOKEN=abc'));
list = await events();
let evt = lastEvent(list, (e) => e.type === 'collection' && e.filename === '.env');
check('raw 事件带解析后的变量', evt?.variables?.length === 2 && evt?.variables?.[0]?.name === 'TOKEN', JSON.stringify(evt?.variables));

const variables = [
  { name: 'TOKEN', value: 'xyz' },
  { name: 'MULTI', value: 'a\nb' }
];
const savedVars = await invoke('renderer:save-dotenv-variables', slash(collectionDir), variables, '.env');
check('save-dotenv-variables 成功', !savedVars?.__error, savedVars?.__error || '');
const diskRaw = fs.readFileSync(path.join(collectionDir, '.env'), 'utf8');
check('变量表序列化为 dotenv', diskRaw.includes('TOKEN=xyz') && diskRaw.includes('MULTI="a\\nb"'), JSON.stringify(diskRaw));
list = await events();
evt = lastEvent(list, (e) => e.type === 'collection' && e.filename === '.env');
check('processEnvVariables 推给前端', evt?.processEnvVariables?.TOKEN === 'xyz', JSON.stringify(evt?.processEnvVariables));

let state = await storeSlice();
let collectionState = state?.collections?.find((c) => slash(c.pathname) === slash(collectionDir));
check(
  'Redux 集合拿到 dotEnvFiles 与 process.env',
  collectionState?.dotEnvFiles?.length === 1 && collectionState?.processEnvVariables?.TOKEN === 'xyz',
  JSON.stringify(collectionState)
);

await invoke('renderer:create-dotenv-file', slash(collectionDir), '.env.local');
await invoke('renderer:save-dotenv-raw', slash(collectionDir), 'TOKEN=local\nONLY=1\n', '.env.local');
list = await events();
evt = lastEvent(list, (e) => e.type === 'collection' && e.filename === '.env.local');
check(
  '主 .env 覆盖 .env.local 的同名变量',
  evt?.processEnvVariables?.TOKEN === 'xyz' && evt?.processEnvVariables?.ONLY === '1',
  JSON.stringify(evt?.processEnvVariables)
);

const removed = await invoke('renderer:delete-dotenv-file', slash(collectionDir), '.env.local');
check('delete-dotenv-file 成功', !removed?.__error, removed?.__error || '');
check('.env.local 已从磁盘移除', !fs.existsSync(path.join(collectionDir, '.env.local')));
list = await events();
check(
  '删除推 exists:false',
  Boolean(lastEvent(list, (e) => e.type === 'collection' && e.filename === '.env.local' && e.exists === false)),
  ''
);

const escaped = await invoke('renderer:create-dotenv-file', slash(collectionDir), '../outside.env');
check('路径穿越被拒绝', Boolean(escaped?.__error) && !fs.existsSync(outsideFile), escaped?.__error || '');

// ---------------------------------------------------------------- 工作区级
const wsOpened = await invoke('renderer:open-workspace', slash(workspaceDir));
await sleep(600);
check('工作区可打开', Boolean(wsOpened?.workspaceUid), JSON.stringify(wsOpened).slice(0, 160));
check(
  'workspace-opened 配置带 dotEnvFiles 字段',
  Array.isArray(wsOpened?.workspaceConfig?.dotEnvFiles),
  JSON.stringify(Object.keys(wsOpened?.workspaceConfig || {}))
);

const wsUid = wsOpened?.workspaceUid;
const wsPath = slash(workspaceDir);
await invoke('renderer:create-workspace-dotenv-file', { workspacePath: wsPath, filename: '.env' });
check('工作区 .env 已落盘', fs.existsSync(path.join(workspaceDir, '.env')));
await invoke('renderer:save-workspace-dotenv-raw', {
  workspacePath: wsPath,
  content: 'WS_TOKEN=workspace-raw\n',
  filename: '.env'
});
list = await events();
evt = lastEvent(list, (e) => e.type === 'workspace' && e.filename === '.env');
check('工作区 raw 保存推事件', evt?.processEnvVariables?.WS_TOKEN === 'workspace-raw', JSON.stringify(evt?.processEnvVariables));

await invoke('renderer:save-workspace-dotenv-variables', {
  workspacePath: wsPath,
  variables: [{ name: 'WS_TOKEN', value: 'workspace-vars' }],
  filename: '.env'
});
check('工作区变量表写入磁盘', fs.readFileSync(path.join(workspaceDir, '.env'), 'utf8').includes('WS_TOKEN=workspace-vars'));
state = await storeSlice();
const wsState = state?.workspaces?.find((w) => w.uid === wsUid);
check(
  'Redux 工作区拿到 process.env',
  wsState?.dotEnvFiles?.length === 1 && wsState?.processEnvVariables?.WS_TOKEN === 'workspace-vars',
  JSON.stringify(wsState)
);

await invoke('renderer:delete-workspace-dotenv-file', { workspacePath: wsPath, filename: '.env' });
check('工作区 .env 已删除', !fs.existsSync(path.join(workspaceDir, '.env')));
list = await events();
check(
  '工作区删除推 exists:false',
  Boolean(lastEvent(list, (e) => e.type === 'workspace' && e.filename === '.env' && e.exists === false)),
  ''
);

const failed = results.filter((r) => !r.ok);
console.log(`\n${results.length - failed.length}/${results.length} 通过`);
try {
  app.kill();
} catch {}
process.exit(failed.length ? 1 : 0);
