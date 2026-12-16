// 底部 Devtools 面板翻译回归：直接加载 translateDom.js 测 translateString，
// 不需要启动应用。用法：node scripts/verify-i18n.mjs
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const src = fs.readFileSync(path.join(root, 'web/src/i18n/translateDom.js'), 'utf8');
const { translateString } = await import(
  `data:text/javascript;base64,${Buffer.from(src).toString('base64')}`
);

const cases = [
  ['Console', '控制台'],
  ['Network', '网络'],
  ['Performance', '性能'],
  ['Terminal', '终端'],
  ['No logs to display', '暂无日志'],
  ['Logs will appear here as your application runs', '应用运行时，日志将显示在此处'],
  ['Filter by Type', '按类型筛选'],
  ['Filter logs by type', '按类型筛选日志'],
  ['Clear all logs', '清除所有日志'],
  ['Close console', '关闭控制台'],
  ['Sessions', '会话'],
  ['New Terminal Session', '新建终端会话'],
  ['No active sessions', '暂无活动会话'],
  ['No terminal session selected', '未选择终端会话'],
  ['Total CPU usage', '总 CPU 使用率'],
  ['Current memory usage', '当前内存使用量'],
  ['Process runtime', '进程运行时长'],
  ['View:', '视图：'],
  ['Cumulative (All Processes)', '累计（所有进程）'],
  // 二元选项里的 no 仍应是「否」；句子里的 no 不再误译成「否」
  ['No', '否'],
  ['No Environment', '无环境'],
  // UI 审计补齐
  ['More actions', '更多操作'],
  ['Add new API Spec', '新建 API 规范'],
  ['No API Specs found.', '暂无 API 规范'],
  ['Connect to Git', '连接到 Git'],
  ['Reveal in File Explorer', '在文件资源管理器中显示'],
  ['Open in Terminal', '在终端中打开'],
  ['Switch to File Mode', '切换到文件模式'],
  ['Safe Mode', '安全模式'],
  ['Ready to get started?', '准备好开始了吗？'],
  ['Assert', '断言'],
  ['collection environment', '个集合环境'],
  ['requests in collection', '个集合请求'],
  ['global environment', '全局环境'],
  ['Best Practices', '最佳实践'],
  ['Include request/response examples', '包含请求/响应示例'],
  ['Themes', '主题'],
  ['Code Editor Font', '代码编辑器字体'],
  ['Separate hosts with commas. Wildcards are supported.', '用逗号分隔主机，支持通配符。'],
  ['Reopen Last Closed Tab', '重新打开最近关闭的标签页'],
  ['No mock servers yet.', '暂无 Mock 服务'],
  ['No cookies found', '暂无 Cookie'],
  ['Requests will appear here as you make API calls', '发送 API 请求后，请求将显示在此处'],
  ['Generate Docs', '生成文档'],
  ['Client Certificates', '客户端证书'],
  ['Proto Files (', 'Proto 文件（'],
  ['Import Paths (', '导入路径（'],
  ['Set defaults for new requests and the environment this collection opens with.', '为新请求以及此集合打开时使用的环境设置默认值。'],
  ['Selected by default for new requests.', '默认选中，用于新建请求。'],
  ['request', '个请求'],
  ['in collection', ''],
  ['9 requests in collection', '9 个集合请求'],
  ['0 collection environments', '0 个集合环境'],
  ['SSL/TLS Certificate Verification', 'SSL/TLS 证书验证'],
  ['Auto Save', '自动保存'],
  ['Font Size', '字体大小'],
  ['System Proxy', '系统代理'],
  ['Show password', '显示密码'],
  ['Close All Tabs', '关闭全部标签页'],
  ['Search Sidebar', '搜索侧栏'],
  ['Reset Zoom', '重置缩放'],
  ['View docs', '查看文档'],
  ['Manage Workspace', '管理工作区'],
  ['Client certificates', '客户端证书'],
  ['Create Mock server', '新建 Mock 服务端'],
  ['Create mock server', '新建 Mock 服务端'],
  ['Timeline', '时间线'],
  ['This is a collection file, not an environment file. Select a Postman environment file (*.postman_environment.json) or a Bruno environment file.',
    '这是集合文件，不是环境文件。请选择 Postman 环境文件（*.postman_environment.json）或 Bruno 环境文件。'],
  ['PHMECS.postman_collection.json', 'PHMECS.postman_collection.json'],
  ['PHMECS.postman_environment.json', 'PHMECS.postman_environment.json'],
  // 网络面板的域名 / 路径列是数据，翻成「令牌.sensenova.cn」会让用户以为域名变了
  ['token.sensenova.cn', 'token.sensenova.cn'],
  ['api.example.com:8443', 'api.example.com:8443'],
  ['127.0.0.1:8080', '127.0.0.1:8080'],
  ['/v1/session/token', '/v1/session/token'],
  ['/scooper-core-rest/data/system/authManage/loginTo?accUsernameOrMobile=bdrmyy1',
    '/scooper-core-rest/data/system/authManage/loginTo?accUsernameOrMobile=bdrmyy1'],
  // 集合路径同理：曾被翻成「…/bruno-inherit-test/集合」
  ['C:/opt/bruno-rs/北大人医综合管理平台-2', 'C:/opt/bruno-rs/北大人医综合管理平台-2'],
  ['C:\\opt\\bruno-rs\\collection', 'C:\\opt\\bruno-rs\\collection'],
  // 响应头里的 HTTP 方法是枚举值：access-control-allow-methods 曾被翻成「…, 删除, …」
  ['GET, POST, PUT, DELETE, PATCH, OPTIONS', 'GET, POST, PUT, DELETE, PATCH, OPTIONS'],
  ['DELETE', 'DELETE'],
  ['OPTIONS', 'OPTIONS'],
  // 但大小写混排的按钮文案仍要翻
  ['Delete', '删除'],
  // 请求头面板：分组标题与展开按钮属于界面文案，逐词翻译会拼出
  // 「Inherited & 运行时长请求头」「请求请求头 (0)」这样的病句
  ['Inherited & Runtime Headers', '继承与运行时请求头'],
  ['Request Headers', '请求头'],
  ['Show Additional Headers (5)', '显示额外请求头 (5)'],
  ['Hide Additional Headers', '隐藏额外请求头'],
  // 继承头的来源提示带动态名称，逐词翻译会留下「打开请求头 in 集合 “Demo”」
  ['Open headers in collection “Demo”', '打开集合“Demo”的请求头'],
  ['Open headers in folder “Apis”', '打开文件夹“Apis”的请求头'],
  ['Automatically added at runtime', '运行时自动添加'],
  ['Automatically added at runtime. Required by HTTP, cannot be omitted', '运行时自动添加。HTTP 协议必需，不可省略'],
  ['Unnamed', '未命名'],
  ['Header name cannot contain spaces or newlines', '请求头名称不能包含空格或换行'],
  // 保存成功 toast：逐词翻只剩 saved / successfully 两个英文词，
  // byWords 见连续英文就放弃，整句会保持英文。
  ['Request saved successfully', '请求已保存'],
  ['Changes saved successfully', '更改已保存'],
  ['Collection Settings saved successfully', '集合设置已保存'],
  ['Documentation saved successfully', '文档已保存'],
  ['Collection created!', '集合已创建'],
  ['Collection renamed!', '集合已重命名'],
  ['Copied to clipboard', '已复制到剪贴板'],
  ['Could not copy the code', '无法复制代码'],
  ['Cookie added successfully', 'Cookie 已添加'],
  ['All shortcuts have been reset to default', '所有快捷键已恢复默认'],
  // 移除集合确认弹窗（截图里整段英文的那两句）
  ['Are you sure you want to close the following collection in Bruno?', '确定要关闭 Bruno 中的以下集合吗？'],
  ['Are you sure you want to close all 3 collections from this workspace?', '确定要从当前工作区移除这 3 个集合吗？'],
  ['It will still be available in the filesystem at the above location and can be re-opened later.',
    '文件仍保留在上面的位置，稍后可以重新打开。'],
  ['They will still be available in the filesystem at the above location and can be re-opened later.',
    '文件仍保留在上面的位置，稍后可以重新打开。'],
  ['Collection not found', '找不到集合'],
  ['2 Collections removed from workspace', '2 个集合已从工作区移除'],
  ['Failed to remove: demo', '移除失败：demo'],
  ['Error removing collection demo', '移除集合 demo 失败'],
  // 未保存草稿确认弹窗
  ['Save and Remove', '保存并移除'],
  ['Remove without saving', '不保存并移除'],
  ['Discard All and Remove', '放弃全部并移除'],
  ['Save All and Remove', '全部保存并移除'],
  ['Please save or discard transient requests first', '请先保存或放弃临时请求'],
  ['These requests need to be saved individually before closing the collection.',
    '这些请求需要在关闭集合前逐个保存。'],
  ['Saved Request (2)', '已保存的请求（2）'],
  ['Transient Requests (3)', '临时请求（3）'],
  ['Other Changes (2)', '其他更改（2）'],
  ['...3 additional requests not shown', '……另有 3 个请求未显示'],
  ['2 folders', '2 个文件夹'],
  ['items.', '项。'],
  // 退出前未保存确认弹窗（整句被数量 span 拆成前缀 / 数字 / 后缀）
  ['Do you want to save the changes you made to the following', '是否要保存对以下'],
  ['item?', '项所做的更改？'],
  ['items?', '项所做的更改？'],
  ['Inspect tab', '定位到标签页'],
  // 概览页 / 工作区集合操作 toast
  ['Collection "demo" could not be opened', '集合“demo”无法打开'],
  ['Collection "demo" does not exist on disk', '磁盘上不存在集合“demo”'],
  ['Removed "demo" from the workspace', '已将“demo”从工作区移除'],
  ['Error opening the folder', '打开文件夹失败'],
  ['Failed to copy URL', '复制地址失败'],
  // 关闭 / 移除工作区确认
  ['Are you sure you want to close workspace', '确定要关闭工作区'],
  ['Are you sure you want to remove workspace', '确定要移除工作区'],
  ['It will still be available in the file system at the above location and can be re-opened later.',
    '文件仍保留在上面的位置，稍后可以重新打开。'],
  ['The workspace will still be available in the file system and can be re-opened later.',
    '工作区的文件仍保留在磁盘上，稍后可以重新打开。']
];

let failed = 0;
for (const [input, expected] of cases) {
  const actual = translateString(input);
  if (actual !== expected) {
    console.error(`FAIL  ${JSON.stringify(input)} => ${JSON.stringify(actual)}，期望 ${JSON.stringify(expected)}`);
    failed++;
  }
}

if (failed) {
  console.error(`verify-i18n: ${cases.length - failed}/${cases.length} passed`);
  process.exit(1);
}
console.log(`verify-i18n: ${cases.length}/${cases.length} passed`);
