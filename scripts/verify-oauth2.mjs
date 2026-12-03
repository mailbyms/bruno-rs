// 验证 OAuth2 授权码 / implicit 两条交互链路 + 取消 + 清缓存：
//   1) 授权码：本地回环收 code（callbackUrl 留空）→ 换 token → credentials 回到前端
//   2) PKCE：code_challenge/code_verifier 成对出现
//   3) 用户填了 callbackUrl：走授权窗口拦截（不依赖本地监听）
//   4) implicit：从 URL fragment 取 access_token
//   5) 取消：清掉进行中的授权，调用以「已取消」失败
//   6) 清缓存：clear-oauth2-cache 后再次获取会重新打 token 端点
//   7) client_credentials 不走授权窗口
//
// 用法：node scripts/verify-oauth2.mjs   （需先 npm run build:app）
import os from 'node:os';
import path from 'node:path';
import fs from 'node:fs';
import http from 'node:http';
import { spawn } from 'node:child_process';

const CDP_PORT = Number(process.env.CDP_PORT || 9241);
const APP = path.resolve('target/release/bruno-rs.exe');
const workDir = path.join(os.tmpdir(), 'bruno-rs-oauth2');
const dataDir = path.join(workDir, 'data');
const userDataDir = path.join(workDir, 'webview2');
const collectionDir = path.join(workDir, 'collection');

fs.rmSync(workDir, { recursive: true, force: true });
[dataDir, userDataDir, collectionDir].forEach((d) => fs.mkdirSync(d, { recursive: true }));
fs.writeFileSync(
  path.join(collectionDir, 'opencollection.yml'),
  ['opencollection: "1.0.0"', 'info:', '  name: OAuth2Check', 'bundled: false', ''].join('\n')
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

// ---------------------------------------------------------------- 假授权服务器
const tokenRequests = [];
const authorizeRequests = [];
let authorizeMode = 'code'; // code | implicit | hang

const server = http.createServer((req, res) => {
  const url = new URL(req.url, `http://127.0.0.1:${server.address().port}`);
  if (url.pathname === '/authorize') {
    authorizeRequests.push(Object.fromEntries(url.searchParams));
    if (authorizeMode === 'hang') {
      // 不响应：模拟用户还没在授权页点「同意」
      return;
    }
    const redirect = url.searchParams.get('redirect_uri');
    const state = url.searchParams.get('state');
    if (authorizeMode === 'implicit') {
      const target = `${redirect}#access_token=implicit-token&token_type=Bearer&expires_in=3600&state=${state}`;
      res.writeHead(302, { Location: target });
      return res.end();
    }
    const target = `${redirect}?code=code-123&state=${state}`;
    res.writeHead(302, { Location: target });
    return res.end();
  }
  if (url.pathname === '/api') {
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ authorization: req.headers.authorization || '' }));
    return;
  }
  if (url.pathname === '/token' && req.method === 'POST') {
    let body = '';
    req.on('data', (chunk) => (body += chunk));
    req.on('end', () => {
      tokenRequests.push(body);
      const payload = JSON.stringify({
        access_token: `token-${tokenRequests.length}`,
        token_type: 'Bearer',
        expires_in: 3600,
        refresh_token: 'refresh-1'
      });
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(payload);
    });
    return;
  }
  res.writeHead(404).end('not found');
});
await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
const authPort = server.address().port;
const base = `http://127.0.0.1:${authPort}`;

// ---------------------------------------------------------------- 启动应用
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
await evaluate(
  `window.__TAURI_INTERNALS__.invoke('open_collection', { pathname: ${JSON.stringify(collectionDir.replace(/\\/g, '/'))} })`
);

const invoke = (cmd, args) =>
  evaluate(
    `window.__TAURI_INTERNALS__.invoke(${JSON.stringify(cmd)}, ${JSON.stringify(args)}).catch((e) => ({ __error: String(e) }))`
  );

// 前端传的是「request 对象」本身（item.draft.request），auth 在它下面
const requestPayload = (oauth2) => ({
  method: 'GET',
  url: `${base}/protected`,
  headers: [],
  params: [],
  auth: { mode: 'oauth2', oauth2 }
});
const collectionPayload = () => ({ uid: 'collectionuid1', pathname: collectionDir.replace(/\\/g, '/'), root: {} });

// ---------------------------------------------------------------- 1) 授权码 + 本地回环
authorizeMode = 'code';
const codeFlow = await invoke('fetch_oauth2_credentials', {
  payload: {
    itemUid: 'requid1',
    request: requestPayload({
      grantType: 'authorization_code',
      authorizationUrl: `${base}/authorize`,
      accessTokenUrl: `${base}/token`,
      clientId: 'client-1',
      clientSecret: 'secret-1',
      scope: 'openid',
      credentialsId: 'cred-1',
      callbackUrl: '',
      pkce: false,
      credentialsPlacement: 'body'
    }),
    collection: collectionPayload()
  }
});
check(
  '授权码流程拿到 access_token',
  codeFlow?.credentials?.access_token === 'token-1',
  JSON.stringify(codeFlow?.credentials || codeFlow)
);
check(
  '授权请求带 response_type=code 与 state',
  authorizeRequests[0]?.response_type === 'code' && Boolean(authorizeRequests[0]?.state),
  JSON.stringify(authorizeRequests[0] || {})
);
check(
  'callbackUrl 留空时用 127.0.0.1 回环地址',
  /^http:\/\/127\.0\.0\.1:\d+\/callback$/.test(authorizeRequests[0]?.redirect_uri || ''),
  authorizeRequests[0]?.redirect_uri
);
check(
  'token 交换带 code 与 redirect_uri',
  /(^|&)code=code-123(&|$)/.test(tokenRequests[0] || '') &&
    /redirect_uri=http%3A%2F%2F127\.0\.0\.1/.test(tokenRequests[0] || ''),
  tokenRequests[0]
);
check('凭据落盘到数据目录', fs.existsSync(path.join(dataDir, 'oauth2-credentials.json')));

// ---------------------------------------------------------------- 2) PKCE
authorizeMode = 'code';
const pkceFlow = await invoke('fetch_oauth2_credentials', {
  payload: {
    request: requestPayload({
      grantType: 'authorization_code',
      authorizationUrl: `${base}/authorize`,
      accessTokenUrl: `${base}/token`,
      clientId: 'client-1',
      credentialsId: 'cred-pkce',
      pkce: true,
      credentialsPlacement: 'body'
    }),
    collection: collectionPayload()
  }
});
const pkceAuth = authorizeRequests.at(-1) || {};
check(
  'PKCE 授权请求带 S256 challenge',
  pkceAuth.code_challenge_method === 'S256' && (pkceAuth.code_challenge || '').length > 20,
  JSON.stringify({ m: pkceAuth.code_challenge_method, len: (pkceAuth.code_challenge || '').length })
);
check(
  'PKCE token 交换带 code_verifier',
  /code_verifier=[A-Za-z0-9_-]{20,}/.test(tokenRequests.at(-1) || ''),
  tokenRequests.at(-1)
);
check('PKCE 也拿到 token', pkceFlow?.credentials?.access_token === `token-${tokenRequests.length}`);

// ---------------------------------------------------------------- 3) 用户自带 callbackUrl（窗口拦截）
authorizeMode = 'code';
const customCallback = await invoke('fetch_oauth2_credentials', {
  payload: {
    request: requestPayload({
      grantType: 'authorization_code',
      authorizationUrl: `${base}/authorize`,
      accessTokenUrl: `${base}/token`,
      clientId: 'client-1',
      credentialsId: 'cred-custom',
      callbackUrl: 'https://oauth.example.test/callback',
      credentialsPlacement: 'body'
    }),
    collection: collectionPayload()
  }
});
check(
  '自带 callbackUrl 时仍能完成授权（窗口拦截）',
  customCallback?.credentials?.access_token?.startsWith('token-'),
  JSON.stringify(customCallback?.credentials || customCallback).slice(0, 120)
);
check(
  '自带 callbackUrl 原样透传给授权服务器',
  authorizeRequests.at(-1)?.redirect_uri === 'https://oauth.example.test/callback',
  authorizeRequests.at(-1)?.redirect_uri
);

// ---------------------------------------------------------------- 4) implicit
authorizeMode = 'implicit';
const implicitFlow = await invoke('fetch_oauth2_credentials', {
  payload: {
    request: requestPayload({
      grantType: 'implicit',
      authorizationUrl: `${base}/authorize`,
      clientId: 'client-1',
      credentialsId: 'cred-implicit',
      tokenHeaderPrefix: 'Bearer'
    }),
    collection: collectionPayload()
  }
});
check(
  'implicit 从 fragment 拿到 token',
  implicitFlow?.credentials?.access_token === 'implicit-token',
  JSON.stringify(implicitFlow?.credentials || implicitFlow)
);
check(
  'implicit 授权请求用 response_type=token',
  authorizeRequests.at(-1)?.response_type === 'token',
  JSON.stringify(authorizeRequests.at(-1) || {})
);

// ---------------------------------------------------------------- 5) 取消
authorizeMode = 'hang';
const cancelRun = invoke('fetch_oauth2_credentials', {
  payload: {
    request: requestPayload({
      grantType: 'authorization_code',
      authorizationUrl: `${base}/authorize`,
      accessTokenUrl: `${base}/token`,
      clientId: 'client-1',
      credentialsId: 'cred-cancel',
      callbackUrl: 'https://oauth.example.test/callback'
    }),
    collection: collectionPayload()
  }
});
// 等授权窗口起来
await sleep(2500);
const progress = await invoke('oauth2_authorization_in_progress', {});
check('授权进行中可查询', progress === true, String(progress));
const cancelled = await invoke('cancel_oauth2_authorization', {});
const cancelResult = await cancelRun;
check(
  '取消后调用以「已取消」失败',
  Boolean(cancelResult?.__error) && /取消/.test(cancelResult.__error),
  String(cancelResult?.__error).slice(0, 80)
);
check('取消接口返回 cancelled=true', cancelled?.success === true && cancelled?.cancelled === true, JSON.stringify(cancelled));

// ---------------------------------------------------------------- 6) 清缓存
const cleared = await invoke('clear_oauth2_cache', {
  collectionUid: 'collectionuid1',
  url: `${base}/token`,
  credentialsId: 'cred-1'
});
check('clear-oauth2-cache 命中并删除', cleared?.success === true && cleared?.cleared === true, JSON.stringify(cleared));

// ---------------------------------------------------------------- 7) client_credentials
authorizeMode = 'code';
const authorizeCountBefore = authorizeRequests.length;
const ccFlow = await invoke('fetch_oauth2_credentials', {
  payload: {
    request: requestPayload({
      grantType: 'client_credentials',
      accessTokenUrl: `${base}/token`,
      clientId: 'client-1',
      clientSecret: 'secret-1',
      credentialsId: 'cred-cc',
      credentialsPlacement: 'basic_auth_header'
    }),
    collection: collectionPayload()
  }
});
check(
  'client_credentials 不走授权窗口',
  authorizeRequests.length === authorizeCountBefore && ccFlow?.credentials?.access_token?.startsWith('token-'),
  JSON.stringify(ccFlow?.credentials || ccFlow)
);
check(
  'basic_auth_header 不把 client_secret 放进表单',
  !/client_secret=/.test(tokenRequests.at(-1) || '') && /grant_type=client_credentials/.test(tokenRequests.at(-1) || ''),
  tokenRequests.at(-1)
);

// ---------------------------------------------------------------- 8) 发送请求时自动带上 token
const sendItem = (oauth2) => ({
  uid: 'requid-send',
  type: 'http-request',
  name: 'Send',
  request: {
    method: 'GET',
    url: `${base}/api`,
    headers: [],
    params: [],
    auth: { mode: 'oauth2', oauth2 }
  }
});
const sendResult = await invoke('send_http_request', {
  input: {
    item: sendItem({
      grantType: 'client_credentials',
      accessTokenUrl: `${base}/token`,
      clientId: 'client-1',
      clientSecret: 'secret-1',
      credentialsId: 'cred-cc',
      credentialsPlacement: 'basic_auth_header'
    }),
    collection: collectionPayload(),
    environment: null,
    variables: null
  }
});
const sentAuth = sendResult?.data?.authorization || '';
check(
  '发送请求复用缓存里的 token',
  /^Bearer token-\d+$/.test(sentAuth),
  JSON.stringify({ auth: sentAuth, error: sendResult?.error })
);

// 授权码流程缓存过期前也应直接复用（不再次开窗口）
authorizeMode = 'code';
const authorizeCount2 = authorizeRequests.length;
const sendCode = await invoke('send_http_request', {
  input: {
    item: sendItem({
      grantType: 'authorization_code',
      authorizationUrl: `${base}/authorize`,
      accessTokenUrl: `${base}/token`,
      clientId: 'client-1',
      credentialsId: 'cred-pkce',
      pkce: true,
      credentialsPlacement: 'body'
    }),
    collection: collectionPayload(),
    environment: null,
    variables: null
  }
});
check(
  '授权码流程发送时复用缓存且不再开授权窗口',
  /^Bearer token-/.test(sendCode?.data?.authorization || '') && authorizeRequests.length === authorizeCount2,
  JSON.stringify({ auth: sendCode?.data?.authorization, opened: authorizeRequests.length - authorizeCount2 })
);

// ---------------------------------------------------------------- 汇总
const failed = results.filter((r) => !r.ok);
console.log(`\n${results.length - failed.length}/${results.length} 通过`);
try {
  await evaluate(`window.__TAURI_INTERNALS__.invoke('app_ready', {})`);
} catch {
  // ignore
}
app.kill();
server.close();
process.exit(failed.length === 0 ? 0 : 1);
