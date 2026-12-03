// 验证导入导出闭环：
//   1) Postman 集合：convert → import_collection，落盘结构正确
//   2) Postman 环境：把转换结果（前端 postmanToBrunoEnvironment 的形状）交给
//      create_environment，环境 yml 要真的写进 environments/
//   3) 环境导出：export_environment 写出 JSON
//   4) 工作区导出：export_workspace(targetPath) 的 zip 里有 workspace.yml、
//      工作区内的集合，以及登记在工作区目录之外的集合（挂到 collections/<name>）
//
// 用法：node scripts/verify-import-export.mjs  （需先 npm run build:app）
import os from 'node:os';
import path from 'node:path';
import fs from 'node:fs';
import { spawn, spawnSync } from 'node:child_process';

const CDP_PORT = Number(process.env.CDP_PORT || 9245);
const APP = path.resolve('target/release/bruno-rs.exe');
const workDir = path.join(os.tmpdir(), 'bruno-rs-import-export');
const dataDir = path.join(workDir, 'data');
const userDataDir = path.join(workDir, 'webview2');
const workspaceDir = path.join(workDir, 'workspace');
const demoDir = path.join(workspaceDir, 'collections', 'Demo');
const externalDir = path.join(workDir, 'external', 'Ext');
const exportDir = path.join(workDir, 'export');

fs.rmSync(workDir, { recursive: true, force: true });
[dataDir, userDataDir, demoDir, externalDir, exportDir].forEach((d) =>
  fs.mkdirSync(d, { recursive: true })
);
fs.writeFileSync(path.join(workspaceDir, 'workspace.yml'), 'info:\n  name: WS\n');
for (const dir of [demoDir, externalDir]) {
  fs.writeFileSync(
    path.join(dir, 'opencollection.yml'),
    'opencollection: "1.0.0"\ninfo:\n  name: ' + path.basename(dir) + '\nbundled: false\n'
  );
  fs.writeFileSync(
    path.join(dir, 'ping.yml'),
    ['info:', '  name: Ping', '  type: http', '  seq: 1', 'http:', '  method: GET', '  url: http://127.0.0.1:9/ping', ''].join('\n')
  );
}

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

await evaluate(`(async () => {
  for (let i = 0; i < 120; i++) {
    if (document.querySelector('[data-testid="app-titlebar"]')) return true;
    await new Promise((r) => setTimeout(r, 100));
  }
  return false;
})()`);
await sleep(400);

const invoke = (cmd, args) =>
  evaluate(
    `window.__TAURI_INTERNALS__.invoke(${JSON.stringify(cmd)}, ${JSON.stringify(args)}).catch((e) => ({ __error: String(e) }))`
  );
const slash = (p) => p.replace(/\\/g, '/');

// 两个集合都打开一次：外部集合会进默认工作区的 collections 列表
await invoke('open_collection', { pathname: slash(demoDir) });
await invoke('open_collection', { pathname: slash(externalDir) });
await sleep(300);

// ---------------------------------------------------------------- 1) Postman 集合导入
const postman = JSON.parse(fs.readFileSync('test/PHMECS.postman_collection.json', 'utf8'));
// 返回值是 `{ collection, issues }`：真正能导入的是里面那层 collection
const converted = await invoke('convert_postman_to_bruno', { collection: postman, options: null });
const convertedCollection = converted?.collection;
check(
  'Postman 集合转换出条目',
  Array.isArray(convertedCollection?.items) && convertedCollection.items.length > 0,
  `items=${convertedCollection?.items?.length ?? 0} issues=${converted?.issues?.length ?? 0}`
);

const importTarget = path.join(workDir, 'imported');
fs.mkdirSync(importTarget, { recursive: true });
const imported = await invoke('import_collection', {
  collection: convertedCollection,
  collectionLocation: slash(importTarget),
  options: null
});
// 命令返回 `{ success: { items, mounted } }`（前端按 `res.success.items` 读）
const importedItems = imported?.success?.items || [];
check(
  'import_collection 返回成功',
  importedItems.length === 1 && Array.isArray(imported?.success?.mounted),
  JSON.stringify(imported).slice(0, 200)
);
const importedPath = importedItems[0]?.path || '';
check(
  '导入后生成 opencollection.yml',
  Boolean(importedPath) && fs.existsSync(path.join(importedPath, 'opencollection.yml')),
  importedPath || JSON.stringify(imported)
);
const importedYmls = importedPath
  ? fs.readdirSync(importedPath).filter((f) => f.endsWith('.yml') && f !== 'opencollection.yml')
  : [];
check('导入后写出请求文件', importedYmls.length > 0, `${importedYmls.length} 个`);

// ---------------------------------------------------------------- 2) Postman 环境导入
// 前端 postmanToBrunoEnvironment 的输出形状：{ name, variables:[{name,value,enabled}], color, extends }
const env = await invoke('create_environment', {
  collectionPathname: slash(demoDir),
  name: 'Postman SIT',
  variables: [
    { name: 'baseUrl', value: 'https://sit.example.com', enabled: true, secret: false },
    { name: 'token', value: 'abc', enabled: true, secret: true }
  ],
  color: '#2f6fed',
  inheritedEnvironmentName: null
});
const envFile = path.join(demoDir, 'environments', 'Postman SIT.yml');
check('Postman 环境导入后落盘', fs.existsSync(envFile), envFile);
const envText = fs.existsSync(envFile) ? fs.readFileSync(envFile, 'utf8') : '';
check(
  '环境文件带变量与继承字段',
  envText.includes('baseUrl') && envText.includes('https://sit.example.com'),
  envText.split('\n').slice(0, 4).join(' | ')
);

// ---------------------------------------------------------------- 3) 环境导出
const exportPayload = {
  environments: [
    {
      name: env?.name || 'Postman SIT',
      variables: (env?.variables || []).map((v) => ({ name: v.name, value: v.value, enabled: v.enabled })),
      color: env?.color ?? undefined
    }
  ],
  environmentType: 'collection',
  format: 'json',
  filePath: slash(exportDir),
  exportFormat: 'folder'
};
const exported = await invoke('export_environment', { payload: exportPayload });
const exportedFile = path.join(exportDir, 'Postman SIT.json');
check('环境导出写出 JSON', fs.existsSync(exportedFile), JSON.stringify(exported || exportedFile));
if (fs.existsSync(exportedFile)) {
  const json = JSON.parse(fs.readFileSync(exportedFile, 'utf8'));
  check(
    '导出内容含变量',
    Array.isArray(json.variables) && json.variables.some((v) => v.name === 'baseUrl'),
    JSON.stringify(json.variables?.map((v) => v.name) || json)
  );
}

// ---------------------------------------------------------------- 4) 工作区导出
const zipPath = path.join(workDir, 'ws.zip');
const wsExport = await invoke('export_workspace', {
  workspacePath: slash(workspaceDir),
  workspaceName: 'WS',
  targetPath: slash(zipPath)
});
check('工作区导出返回目标路径', wsExport?.path === slash(zipPath), JSON.stringify(wsExport));
check('zip 文件存在且非空', fs.existsSync(zipPath) && fs.statSync(zipPath).size > 0);

const unpackDir = path.join(workDir, 'unpacked');
fs.mkdirSync(unpackDir, { recursive: true });
const unzip = spawnSync(
  'powershell',
  ['-NoProfile', '-Command', `Expand-Archive -LiteralPath '${zipPath}' -DestinationPath '${unpackDir}' -Force`],
  { stdio: 'ignore' }
);
if (unzip.status === 0) {
  check('zip 内有 workspace.yml', fs.existsSync(path.join(unpackDir, 'workspace.yml')));
  check(
    'zip 内有工作区内的集合',
    fs.existsSync(path.join(unpackDir, 'collections', 'Demo', 'opencollection.yml'))
  );
  check(
    'zip 内有工作区外的集合',
    fs.existsSync(path.join(unpackDir, 'collections', 'Ext', 'opencollection.yml')),
    wsExport?.externalCollections !== undefined ? `external=${wsExport.externalCollections}` : ''
  );
} else {
  check('zip 解包（PowerShell Expand-Archive）', false, '无法解包，跳过内容断言');
}

const failed = results.filter((r) => !r.ok);
console.log(`\n${results.length - failed.length}/${results.length} 通过`);
try {
  app.kill();
} catch {
  // 已退出
}
process.exit(failed.length ? 1 : 0);
