// 验证：1) 状态栏底部不再有 GitHub 图标；2) 帮助-关于弹窗的 X / 遮罩 / Esc 都能关闭。
// 关键点是菜单栏位于标题栏拖动区（data-tauri-drag-region="deep"）内，
// 弹窗若不挂到 body 上，真实鼠标点击会被拖动区吞掉。
//
// 用法：先起应用（CDP 端口可用 CDP_PORT 覆盖，默认 9231），再 node scripts/verify-about-modal.mjs
const CDP_PORT = Number(process.env.CDP_PORT || 9231);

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

const rectOf = (selector) =>
  evaluate(`(() => {
    const el = document.querySelector(${JSON.stringify(selector)});
    if (!el) return null;
    const r = el.getBoundingClientRect();
    return { x: r.x + r.width / 2, y: r.y + r.height / 2, w: r.width, h: r.height };
  })()`);

const realClick = async (x, y) => {
  await call('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y, button: 'none', clickCount: 0 });
  await call('Input.dispatchMouseEvent', { type: 'mousePressed', x, y, button: 'left', buttons: 1, clickCount: 1 });
  await call('Input.dispatchMouseEvent', { type: 'mouseReleased', x, y, button: 'left', buttons: 0, clickCount: 1 });
};

const hasAboutModal = () => evaluate(`!!document.querySelector('[data-testid="about-modal"]')`);

// 等首帧
await evaluate(`(async () => {
  for (let i = 0; i < 100; i++) {
    if (document.querySelector('[data-testid="app-titlebar"]')) return true;
    await new Promise((r) => setTimeout(r, 100));
  }
  return false;
})()`);
await sleep(600);

// 1. 状态栏不再有 GitHub 图标
const statusBar = await evaluate(`(() => {
  const bar = document.querySelector('.status-bar');
  if (!bar) return null;
  return {
    github: !!bar.querySelector('[aria-label="Open GitHub Repository"]'),
    labels: [...bar.querySelectorAll('button[aria-label]')].map((b) => b.getAttribute('aria-label'))
  };
})()`);
check('状态栏已移除 GitHub 图标', statusBar && statusBar.github === false, statusBar ? statusBar.labels.join(', ') : '未找到状态栏');

const openAbout = async () => {
  const help = await rectOf('[data-testid="menubar-help"]');
  if (!help) throw new Error('找不到帮助菜单按钮');
  await realClick(help.x, help.y);
  await sleep(400);
  const item = await rectOf('[data-testid="menu-dropdown-about"]');
  if (!item) throw new Error('找不到「关于」菜单项');
  await realClick(item.x, item.y);
  await sleep(600);
  return hasAboutModal();
};

// 2. 打开关于弹窗
check('帮助→关于 可打开弹窗', await openAbout());

const placement = await evaluate(`(() => {
  const el = document.querySelector('[data-testid="about-modal"]');
  if (!el) return null;
  return { inDragRegion: !!el.closest('[data-tauri-drag-region]'), parentIsBody: el.closest('.bruno-modal')?.parentElement === document.body };
})()`);
check('弹窗挂在 body 上（脱离标题栏拖动区）', !!placement && placement.inDragRegion === false, JSON.stringify(placement));

// 3. 点击右上角 X 关闭
const close = await rectOf('[data-testid="modal-close-button"]');
check('弹窗带关闭按钮', !!close);
if (close) {
  await realClick(close.x, close.y);
  await sleep(900);
  check('点击 X 能关闭弹窗', (await hasAboutModal()) === false);
}

// 4. 再打开，点遮罩关闭
await openAbout();
await call('Input.dispatchMouseEvent', { type: 'mousePressed', x: 40, y: 500, button: 'left', buttons: 1, clickCount: 1 });
await call('Input.dispatchMouseEvent', { type: 'mouseReleased', x: 40, y: 500, button: 'left', buttons: 0, clickCount: 1 });
await sleep(900);
check('点击遮罩能关闭弹窗', (await hasAboutModal()) === false);

// 5. 再打开，Esc 关闭
await openAbout();
await call('Input.dispatchKeyEvent', { type: 'keyDown', windowsVirtualKeyCode: 27, key: 'Escape' });
await call('Input.dispatchKeyEvent', { type: 'keyUp', windowsVirtualKeyCode: 27, key: 'Escape' });
await sleep(900);
check('Esc 能关闭弹窗', (await hasAboutModal()) === false);

const failed = results.filter((r) => !r.ok);
console.log(`\n${results.length - failed.length}/${results.length} 通过`);
ws.close();
process.exit(failed.length ? 1 : 0);
