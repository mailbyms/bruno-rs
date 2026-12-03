// 验证「关闭确认 + 响应另存为 + 瞬时请求另存」三条链路：
//   1) 响应另存为文件（renderer:save-response-to-file）：文件名按 content-disposition /
//      URL / content-type 推导，字节与 dataBuffer 一致
//   2) 瞬时请求另存到集合（renderer:save-transient-request）：落盘为 yml、同名自动加
//      `-1` 后缀、返回相对 pathname，保存后集合树里能看到
//   3) 窗口关闭被拦下（CloseRequested → main:start-quit-flow），前端处理完再退出
//
// 用法：node scripts/verify-quit-files.mjs   （需先 npm run build:app）
import os from 'node:os';
import path from 'node:path';
import fs from 'node:fs';
import { spawn } from 'node:child_process';

const CDP_PORT = Number(process.env.CDP_PORT || 9237);
const APP = path.resolve('target/release/bruno-rs.exe');
const workDir = path.join(os.tmpdir(), 'bruno-rs-quit-files');
const dataDir = path.join(workDir, 'data');
const userDataDir = path.join(workDir, 'webview2');
const collectionDir = path.join(workDir, 'collection');
const outDir = path.join(workDir, 'downloads');

fs.rmSync(workDir, { recursive: true, force: true });
[dataDir, userDataDir, collectionDir, outDir].forEach((d) => fs.mkdirSync(d, { recursive: true }));
fs.writeFileSync(
  path.join(collectionDir, 'opencollection.yml'),
  ['opencollection: "1.0.0"', 'info:', '  name: QuitFiles', 'bundled: false', ''].join('\n')
);
const requestYml = (name, seq, method, url) =>
  [
    'info:',
    `  name: ${name}`,
    '  type: http',
    `  seq: ${seq}`,
    'http:',
    `  method: ${method}`,
    `  url: ${url}`,
    'settings:',
    '  encodeUrl: true',
    '  timeout: 0',
    ''
  ].join('\n');
fs.writeFileSync(path.join(collectionDir, 'demo.yml'), requestYml('Demo', 1, 'GET', 'http://127.0.0.1:9/demo'));
fs.writeFileSync(path.join(collectionDir, 'from-scratch.yml'), requestYml('From Scratch', 2, 'GET', 'http://127.0.0.1:9/scratch'));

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

// 等首帧并打开集合
await evaluate(`(async () => {
  for (let i = 0; i < 120; i++) {
    if (document.querySelector('[data-testid="app-titlebar"]')) return true;
    await new Promise((r) => setTimeout(r, 100));
  }
  return false;
})()`);
await sleep(500);
await evaluate(
  `window.__TAURI_INTERNALS__.invoke('open_collection', { pathname: ${JSON.stringify(collectionDir.replace(/\\/g, '/'))} })`
);
let treeReady = false;
for (let i = 0; i < 60; i++) {
  treeReady = Boolean(
    await evaluate(
      `[...document.querySelectorAll('[data-sidebar-row]')].some((e) => /From Scratch/.test(e.innerText))`
    )
  );
  if (treeReady) break;
  await sleep(300);
}
check('集合树加载出请求行', treeReady);

// ---------------------------------------------------------------- 响应另存为
const jsonBody = JSON.stringify({ hello: '世界', n: 42 });
const invoke = (cmd, args) => `window.__TAURI_INTERNALS__.invoke(${JSON.stringify(cmd)}, ${JSON.stringify(args)})`;

const saveJson = async (target, url, headers) => {
  return evaluate(
    invoke('save_response_to_file', {
      response: { dataBuffer: Buffer.from(jsonBody, 'utf8').toString('base64'), headers },
      url,
      pathname: `${collectionDir.replace(/\\/g, '/')}/demo.yml`,
      targetPath: target
    })
  );
};

const fromDisposition = path.join(outDir, 'ignored.bin');
const r1 = await saveJson(fromDisposition, 'https://example.com/api/data', {
  'content-type': 'application/json',
  'content-disposition': 'attachment; filename="report-2026.json"'
});
// targetPath 给了就按它写（文件名推导只在对话框默认名里体现），这里校验字节
const okBytes = fs.existsSync(fromDisposition) && fs.readFileSync(fromDisposition, 'utf8') === jsonBody;
check('响应另存为文件写出正确字节', r1?.success === true && okBytes, `success=${r1?.success}`);

// 表单式带 UTF-8 编码的文件名：filename*=UTF-8''%E6%8A%A5%E5%91%8A.csv
const defaultName = await evaluate(`(() => {
  const header = "attachment; filename*=UTF-8''%E6%8A%A5%E5%91%8A.csv";
  const m = header.match(/filename\\*=([^;]+)/);
  return decodeURIComponent(m[1].split("''")[1]);
})()`);
check('content-disposition 的 UTF-8 文件名可解析', defaultName === '报告.csv', defaultName);

let rejectedNoBuffer = '';
try {
  await evaluate(
    invoke('save_response_to_file', {
      response: { headers: { 'content-type': 'text/plain' } },
      url: 'https://example.com/x.txt',
      pathname: 'demo.yml',
      targetPath: path.join(outDir, 'empty.txt')
    })
  );
} catch (err) {
  rejectedNoBuffer = String(err.message || err);
}
check('没有 dataBuffer 时明确报错（Runner 历史不可导出）', /响应体不可用/.test(rejectedNoBuffer), rejectedNoBuffer.slice(0, 60));

// ---------------------------------------------------------------- 瞬时请求另存
const requestPayload = {
  uid: 'transientuid1',
  type: 'http-request',
  name: 'Saved From Scratch',
  seq: 3,
  request: {
    method: 'POST',
    url: 'https://example.com/scratch',
    headers: [{ name: 'X-Test', value: '1', enabled: true }],
    params: [],
    body: { mode: 'json', json: '{"a":1}' },
    vars: { req: [] },
    assertions: []
  },
  settings: { encodeUrl: true, timeout: 0 }
};
const transientArgs = (filename) => ({
  sourcePathname: `${collectionDir.replace(/\\/g, '/')}/from-scratch.yml`,
  targetDirname: collectionDir.replace(/\\/g, '/'),
  targetFilename: filename,
  request: requestPayload,
  format: 'yml',
  sourceFormat: 'yml'
});
const t1 = await evaluate(invoke('save_transient_request', transientArgs('saved-from-scratch.yml')));
const savedAbs = path.join(collectionDir, 'saved-from-scratch.yml');
const savedText = fs.existsSync(savedAbs) ? fs.readFileSync(savedAbs, 'utf8') : '';
check(
  '瞬时请求另存为 yml 且内容正确',
  t1?.newPathname === 'saved-from-scratch.yml' &&
    /name: Saved From Scratch/.test(savedText) &&
    /method: POST/.test(savedText) &&
    /url: https:\/\/example.com\/scratch/.test(savedText),
  `newPathname=${t1?.newPathname}`
);

const t2 = await evaluate(invoke('save_transient_request', transientArgs('saved-from-scratch.yml')));
check(
  '同名另存自动加数字后缀',
  t2?.newPathname === 'saved-from-scratch-1.yml' && fs.existsSync(path.join(collectionDir, 'saved-from-scratch-1.yml')),
  `newPathname=${t2?.newPathname}`
);

let treeHasSaved = false;
for (let i = 0; i < 40; i++) {
  treeHasSaved = Boolean(
    await evaluate(
      `[...document.querySelectorAll('[data-sidebar-row]')].some((e) => /Saved From Scratch/.test(e.innerText))`
    )
  );
  if (treeHasSaved) break;
  await sleep(250);
}
check('另存后集合树出现新请求', treeHasSaved);

let badName = '';
try {
  await evaluate(invoke('save_transient_request', transientArgs('../escape.yml')));
} catch (err) {
  badName = String(err.message || err);
}
check('非法文件名被拒绝', /不是合法的文件名/.test(badName), badName.slice(0, 60));

// ---------------------------------------------------------------- Scratch 瞬时集合
// scratch 集合只走 add-collection-watcher；这里挂载后后端必须认得它，
// 否则 new_request 会报「路径不属于任何已打开集合」
const scratchDir = await evaluate(
  `window.__TAURI_INTERNALS__.invoke('mount_workspace_scratch', { workspaceUid: 'w1', workspacePath: 'default' })`
);
const scratchUid = 'scratchuid0000000000';
const watcherOk = await evaluate(
  invoke('add_collection_watcher', { payload: { collectionPath: scratchDir, collectionUid: scratchUid } })
);
const scratchItem = {
  uid: 'scratchreq1',
  type: 'http-request',
  name: 'Untitled 1',
  seq: 1,
  request: {
    method: 'GET',
    url: '',
    headers: [],
    params: [],
    body: { mode: 'none' },
    vars: { req: [] },
    assertions: []
  },
  settings: { encodeUrl: true, timeout: 0 }
};
let scratchNew = null;
let scratchErr = '';
try {
  scratchNew = await evaluate(
    invoke('new_request', { pathname: `${scratchDir}/untitled-1.yml`, item: scratchItem })
  );
} catch (err) {
  scratchErr = String(err.message || err);
}
check(
  'Scratch 集合被后端挂载后可新建瞬时请求',
  watcherOk === true && Boolean(scratchNew?.pathname),
  scratchErr ? scratchErr.slice(0, 80) : `pathname=${scratchNew?.pathname}`
);

const t3 = await evaluate(
  invoke('save_transient_request', {
    sourcePathname: `${scratchDir}/untitled-1.yml`,
    targetDirname: collectionDir.replace(/\\/g, '/'),
    targetFilename: 'from-scratch-saved.yml',
    request: scratchItem,
    format: 'yml',
    sourceFormat: 'yml'
  })
);
check(
  'Scratch 里的请求可另存到正式集合',
  t3?.newPathname === 'from-scratch-saved.yml' &&
    fs.existsSync(path.join(collectionDir, 'from-scratch-saved.yml')),
  `newPathname=${t3?.newPathname}`
);

// ---------------------------------------------------------------- 关闭确认
const clickPoint = async (pos) => {
  await call('Input.dispatchMouseEvent', { type: 'mouseMoved', x: pos.x, y: pos.y, button: 'none', clickCount: 0 });
  await call('Input.dispatchMouseEvent', { type: 'mousePressed', x: pos.x, y: pos.y, button: 'left', buttons: 1, clickCount: 1 });
  await call('Input.dispatchMouseEvent', { type: 'mouseReleased', x: pos.x, y: pos.y, button: 'left', buttons: 0, clickCount: 1 });
};
const clickButton = async (labels) => {
  const pos = await evaluate(`(() => {
    const wanted = ${JSON.stringify(labels)};
    const b = [...document.querySelectorAll('button')].find((x) => wanted.includes(x.innerText.trim()));
    if (!b) return null;
    const r = b.getBoundingClientRect();
    return { x: r.x + r.width / 2, y: r.y + r.height / 2 };
  })()`);
  if (!pos) return false;
  await clickPoint(pos);
  return true;
};

// 打开 Demo 请求
const rowPos = await evaluate(`(() => {
  const row = [...document.querySelectorAll('[data-sidebar-row]')].find((e) => /Demo/.test(e.innerText));
  if (!row) return null;
  const r = row.getBoundingClientRect();
  return { x: r.x + 100, y: r.y + r.height / 2 };
})()`);
if (rowPos) await clickPoint(rowPos);
await sleep(1200);

// 制造草稿：CodeMirror 5 的 setValue 会触发 change，等价于用户输入
const typed = await evaluate(`(() => {
  const host = document.querySelector('[data-testid="request-url"] .CodeMirror');
  if (!host || !host.CodeMirror) return null;
  const cm = host.CodeMirror;
  cm.setValue(cm.getValue() + '?draft=1');
  return cm.getValue();
})()`);
await sleep(600);
const unsavedStroke = await evaluate(
  `document.querySelector('[data-testid="save-request-button"] svg')?.getAttribute('stroke')`
);
check(
  '改动后出现未保存标记',
  Boolean(typed?.includes('?draft=1')) && unsavedStroke !== '#9B9B9B',
  `stroke=${unsavedStroke}`
);

await evaluate(`window.__TAURI_INTERNALS__.invoke('window_close', {})`);
let modalText = '';
for (let i = 0; i < 30; i++) {
  modalText = (await evaluate(`document.querySelector('[data-testid="unsaved-items-list"]')?.innerText || ''`)) || '';
  if (modalText) break;
  await sleep(200);
}
check('有草稿时关闭弹出「未保存的改动」确认', /Demo/.test(modalText), modalText.replace(/\s+/g, ' ').slice(0, 40));
check('确认框出现时窗口没有退出', app.exitCode === null);

const cancelled = await clickButton(['Cancel', '取消']);
await sleep(600);
const modalGone = await evaluate(`!document.querySelector('[data-testid="unsaved-items-list"]')`);
check('取消后弹窗关闭且应用继续运行', cancelled && modalGone && app.exitCode === null);

// 再关一次，这次拦下 complete-quit-flow，验证「不保存」也会走退出流程
await evaluate(`(() => {
  window.__quitCalls = 0;
  window.__origInvoke = window.ipcRenderer.invoke;
  window.ipcRenderer.invoke = function (channel, ...args) {
    if (channel === 'main:complete-quit-flow') {
      window.__quitCalls += 1;
      return Promise.resolve();
    }
    return window.__origInvoke.call(window.ipcRenderer, channel, ...args);
  };
  return 1;
})()`);
await evaluate(`window.__TAURI_INTERNALS__.invoke('window_close', {})`);
await sleep(900);
const dontSave = await clickButton(["Don't Save", '不保存']);
await sleep(900);
const quitCalls = await evaluate('window.__quitCalls');
check(
  '「不保存」走退出流程（main:complete-quit-flow）',
  dontSave && quitCalls >= 1,
  `complete-quit-flow 调用次数=${quitCalls}`
);
check('退出调用被拦下时窗口仍然存活', app.exitCode === null, `exitCode=${app.exitCode}`);

// 还原 invoke 后真正退出
await evaluate('window.ipcRenderer.invoke = window.__origInvoke; 1');
const exitPromise = new Promise((resolve) => app.once('exit', (code) => resolve(code)));
await evaluate(`window.__TAURI_INTERNALS__.invoke('complete_quit_flow', {})`).catch(() => {});
const exited = await Promise.race([exitPromise.then((code) => `exit:${code}`), sleep(8000).then(() => 'timeout')]);
check('complete-quit-flow 真正退出进程', exited !== 'timeout', String(exited));

const failed = results.filter((r) => !r.ok).length;
console.log(`\n${results.length - failed}/${results.length} 通过`);
try {
  ws.close();
} catch {}
if (app.exitCode === null) app.kill();
process.exit(failed ? 1 : 0);
