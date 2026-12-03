# Bruno RS

用 Rust + Tauri 2 重写 Bruno API 客户端：保留 Bruno 的 React 前端，用 Rust 实现全部后端逻辑。
**仅支持 OpenCollection YAML 集合格式**（不读 `.bru` / `bruno.json`）。

## 里程碑 1：打开集合 → 发请求 → 看响应（已完成）

已在 Windows 上跑通完整 UI 闭环：

- 启动即恢复上次工作区的集合，侧栏自动展开集合树（启动落在「工作区 Overview」，含快速操作）
- 点击请求 → 打开标签页（Params/Body/Headers/Auth/Vars/Script/Assert/Tests 全部可用）
- 点 Send → 响应面板显示状态码、耗时、大小与格式化 body，断言勾选状态同步
- 嵌套文件夹、JSON body、声明式断言、环境变量插值均按 OpenCollection YAML 语义工作

## 里程碑 2：保存 / 脚本 / 认证（已完成）

- **保存请求落盘**：`save_request` 不再手拼 YAML，改为「读原文件 → 合并 info/http/runtime/settings → 原子写回」。
  未知顶层键、`docs`、未编辑的 settings 键都保留；body 覆盖 json/text/xml/sparql、
  form-urlencoded、multipart-form、file。保存后立即重解析并同步内存索引（`load_request` 返回新值）。
- **QuickJS 脚本**（`rquickjs`）：`runtime.scripts` 的 before-request / after-response 与 `tests` 全部执行。
  **优先兼容 Postman 语法**：`pm.environment/globals/collectionVariables/variables.set/get/has/unset`、
  `pm.set/get`、`pm.test`、`pm.expect`、`pm.response.{code,status,text,json(),headers,time}`、
  `pm.request.{url,method,headers,body}`、`pm.info.*`，以及旧版 `postman.setEnvironmentVariable`。
  变量增量通过 `runtimeVariables` 回传并合并到 collection，跨请求可用；
  历史 `bru.*` / `req.*` / `res.*` / `test()` / `expect()` 仍可用。
- **认证**：basic / bearer / apikey / digest（RFC 7616 MD5，401 挑战后重试）/ WSSE /
  AWS SigV4 / **NTLMv2**（Type1→Type2→Type3 握手，自实现 MD4）/ **OAuth1a**（HMAC-SHA1/256/512、PLAINTEXT，
  header/query/body 三种放置，可选 body hash）/ **Akamai EdgeGrid**（EG1-HMAC-SHA256）。
  OAuth2 支持 client_credentials / password / refresh_token / **authorization_code（含 PKCE）** /
  **implicit**：授权码默认起 127.0.0.1 回环服务收 `code`，填了 callbackUrl 或 implicit 时用应用内授权窗口
  拦截回调（可在偏好里勾选系统浏览器）；token 按 `collectionUid + credentialsId` 缓存在
  `<data>/oauth2-credentials.json`，发送请求时自动复用、过期按 `autoRefreshToken` / `autoFetchToken` 处理，
  「清除缓存」「取消授权」「是否授权中」都已接 `renderer:*` 通道。
- **请求体**：multipart-form（text/file，文件路径相对集合目录解析）与 file/binary。
- **UI 结果**：Tests 页签显示 tests / assertions / before-request / after-response 四组结果，页签角标为总数。

示例集合 `fixtures/scripted`：`scripted.yml`（before-request 改写 URL/header + 3 条 tests + 1 条断言）、
`upload.yml`（multipart 表单 + `{{scriptTag}}` 跨请求变量）。

## 里程碑 3：CRUD / 环境 / Runner / 导出 / Git（已完成）

按「bruno vs postman 差距清单」分三批推进后的结果：第一批（CRUD 与设置）、第二批（Runner / 导出 /
Cookie / 文件监听 / 快照）、第三批只做 Git（Mock Server 与 OpenAPI 导入不做）。

- **请求 / 文件夹 / 集合 CRUD**（`commands/fsops.rs` + `crates/bruno-core/src/ops.rs`）
  - 新建请求（重名自动 `-2` 后缀）、新建文件夹、删除、拖拽移动、改显示名、改文件名、重排序
  - 新建 / 克隆集合与文件夹、集合根「请求默认值」、文件夹根设置（`folder.yml`）
  - 每个写操作后整份重载集合再推 `main:collection-tree-loaded`；**uid 按路径稳定生成**
    （`ops::stable_uid`），前端 `mergeTreeItems` 才能保住草稿与已打开标签页
- **环境**（`commands/env.rs` + `envs.rs`）：集合环境（`<collection>/environments/*.yml`）、
  工作区环境、全局环境（数据目录 `global-environments.json`）的增删改查 / 改名 / 改色 / 继承 / 选中；
  全局环境按「按 uid 合并」写入，所以「保存变量」不会把 name/color 冲掉
- **`.env` 文件**（`dotenv.rs` + `commands/env.rs`）：集合根目录与工作区目录的 `.env*`
  可创建 / 删除 / 按变量表保存 / 按原始文本保存。文件名只允许 `.env` 后接字母、数字、`.` `_` `-`，
  杜绝路径穿越；`.env` 的同名变量覆盖 `.env.local` 等文件，并以 `{{process.env.X}}`
  参与 HTTP / WS / gRPC 插值（未定义时回落到真实进程环境变量）。改动后回推
  `main:dotenv-file-update` / `main:process-env-update`，环境变量面板与请求插值立即同步。
- **偏好设置**：`preferences.json` 深合并持久化，`request.timeout` / `sslVerification` / `proxy`
  直接作用于真实请求（`state::request_defaults()` → `RequestOptions`）
- **集合 Runner**（`runner_batch.rs` + `commands/run.rs`）：按 `main:run-folder-event` 流式推送
  started / queued / request-sent / response-received / test-results / assertion-results / error / ended，
  支持递归、tag 与单个 uid 过滤、请求间隔、取消（`skipped` 计入被过滤与取消的请求）；
  每个请求与单请求共用同一套偏好、代理与 **cookie**（见下）
- **Cookie**（`cookies.rs`）：自实现 CookieJar（reqwest 的 cookie_store 无法枚举），
  解析 `Set-Cookie`、按 domain/path/secure 匹配、跨请求自动带上；Cookies 面板的
  增删改 / raw 字符串互转 / 清空域名全部可用（面板数据按域名分组，`expires` 为毫秒）
- **导出**：集合 zip（`zip` crate，跳过 `.git`/`node_modules`）、集合 YAML、Postman
  collection v2.1、环境 JSON、工作区导出
- **文件监听**（`watcher.rs`）：外部编辑器改动 `*.yml` 后 0.7s 内自动重载并刷新侧栏。
  不引入 `notify`，用「目录指纹（文件名 + mtime + size）轮询」实现，只关心
  `yml/yaml/json/bru` 与 `.env*`，忽略 `node_modules`/`.git`/`dist`/`target`
- **标签页快照**：`snapshot:save/get/clear/get-tabs` 落到数据目录，供下次启动恢复
- **Git**（`git.rs` + `commands/git.rs`）：直接调系统 `git`（Windows 不弹黑框），
  克隆仓库、列远端分支、读集合 remote、连接 / 断开 remote（写入工作区配置）。
  `is_valid_url` 拒绝 `-` 开头的参数注入，并允许 `file://` 与本地绝对路径
- **窗口控制**：最小化 / 最大化 / 全屏 / 关闭 / 缩放 / 开发者工具

一条命令覆盖上述全部通道：`node scripts/verify-batch12.mjs`（46 项断言，走真实 `ipcRenderer`）。

## 里程碑 4：Git 侧栏、UI 恢复、工作区（已完成）

在上面的基础上补齐「用户点得到但点了没用」的那批入口（OpenAPI 同步与 AI 明确不做）。

- **Git 侧栏入口**（`Sidebar/Collections/Collection/CollectionRow`）：集合右键菜单里
  「Connect to Git」/「Update Git Remote」，已连接时额外出现「Disconnect Git Remote」。
  只对属于当前工作区的集合显示（`remote` 存在 `workspace.yml` 的集合条目里）；
  复用 `ConnectGitRemote` / `RemoveGitRemote` 弹窗，成功后由 `main:workspace-config-updated` 刷新菜单文案
- **UI 快照真正接上**：新增 `snapshot_get_collection` / `snapshot_get_sidebar` /
  `snapshot_update_ui_state`。挂载集合时恢复上次选中的环境，启动时恢复侧栏宽度/折叠，
  切换环境时按 patch 回写；标签页恢复沿用 `snapshot_get_tabs`（前端 middleware 负责整份序列化）
- **集合设置落盘**：`update-bruno-config`（版本号等）、`save-collection-security-config`
  （写 `opencollection.yml` 的 `settings.security`，读回同样走该键）；`get-collection-workspaces` /
  `set-collection-workspace` 让「从工作区移除」不再误判断集合是否还被别的工作区引用
- **工作区（多工作区）**：`commands/workspace.rs` + `Settings.workspaces`
  - 每个工作区一个目录，`workspace.yml` 记录 `name` / `collections` / `docs`；
    uid = `stable_uid(path)`，集合条目里可带 `remote`
  - 创建 / 打开目录 / 打开对话框 / 改名 / 关闭（只移出列表，不删目录）/ 保存文档 /
    导入工作区 zip / 导入工作区环境 / `find-unique-folder-name` / `ensure-collections-folder`
  - 默认工作区行为**完全不变**（集合仍存 `settings.json`，`active_workspace_uid` 为空即默认工作区）
  - 启动时逐个回推 `main:workspace-opened`（当前激活那个 `type` 置为 `default` 以便前端切过去），
    再发 `main:workspaces-ready`，由快照里的 `activeWorkspacePath` 决定落到哪个工作区
- **ZIP 导入**：`is-bruno-collection-zip`（识别 `opencollection.yml` / `bruno.json` / `collection.bru`）、
  `import-collection-zip`（解压到 `<location>/<包名>`，自动剥掉 zip 内多余的一层目录，防 zip slip）
- **其它小通道**：`get-system-proxy-variables`（环境变量 + Windows 注册表代理）、
  `refresh-system-proxy` / `refresh-pac-cache` / `clear-http-https-agent-cache`、
  `load-large-request` / `load-request-via-worker`（本实现挂载时已全量读入，直接返回请求内容）、
  `theme-change`（把主题底色同步给窗口，减少启动白闪）

验证脚本：`node scripts/verify-batch3.mjs`（34 项，见下）。

## 里程碑 5：WebSocket 与 gRPC（已完成）

Bruno 的 WS / gRPC 面板原本只有前端，后端通道全返回 null。本轮把两条长尾子系统接上，
并让这两类请求能出现在侧栏、能编辑保存、能真正收发。

- **WebSocket**（`crates/bruno-core/src/ws.rs` + `src-tauri/src/commands/ws.rs` + `hubs.rs`）
  - `renderer:ws:start-connection` / `queue-message` / `send-message` / `close-connection` /
    `connection-status` / `is-connection-active` 全部实现
  - 事件严格对齐 `utils/network/ws-event-listeners.js`：connecting / upgrade / request / open /
    message（incoming+outgoing）/ close / error / disconnecting，payload 一律
    `[requestId, collectionUid, eventData]`
  - `options.connectOnly` 为假时按原版语义把**所有内容非空的消息**排队；单条消息走
    `queue-message`（按 `selectedMessageIndex` 取）。「连接中」阶段消息进无界通道，
    open 之后顺序发出，等价于原版的队列
  - 支持 `settings.timeout`（毫秒）、`settings.keepAliveInterval`（Ping 保活）、
    headers 合并 + basic/bearer/apikey/wsse/oauth2 认证。消息类型沿用前端 `text` / `json` / `xml`；
    若收到 `type: binary` 会按 base64 解码成二进制帧（UI 目前不产生该类型，属防御分支），
    反方向的二进制帧按 UTF-8 宽松解码 + `messageHexdump` 显示
- **gRPC**（`crates/bruno-core/src/grpc.rs` + `grpc_proto.rs` / `grpc_codec.rs` /
  `grpc_reflection.rs` + `commands/grpc.rs`）
  - `grpc:start-connection` / `send-message` / `cancel` / `end` / `cancel-request` /
    `end-request` / `is-connection-active` / `load-methods-proto` / `load-methods-reflection` /
    `generate-sample-message` / `generate-grpcurl`
  - 四种方法都支持（unary / server-streaming / client-streaming / bidi）；描述符来源二选一：
    本地 `.proto`（`protox` 纯 Rust 编译，发布包不需要 protoc）或 **server reflection**
  - 方法列表带 `requestFields` / `sampleRequest`，「重新生成示例消息」不需要缓存描述符；
    `generate-sample-message` 会保留用户已填的值、只补缺失键
  - 事件对齐 `grpc-event-listeners.js`：request / message / response / metadata / status /
    error / server-end-stream，`requestId` 就是 `item.uid`
- **落盘格式**：WS / gRPC 请求在磁盘上是独立段（`websocket:` / `grpc:`），
  `info.type` 分别是 `websocket` / `grpc`；`GrpcDetails` 用 `methodType` / `protoFilePath` /
  `metadata`，消息单条写字符串、多条写变体数组。重新加载时按类型产出前端形状
  （`request.method` / `methodType` / `protoPath`、`body.ws` / `body.grpc`）
- **连接注册表**（`hubs.rs`）：`WsHub` / `GrpcHub` 记 requestId → 连接，
  供 cancel/end/status 用；同一 requestId 重连会先关旧连接，并用**自增代号**保证旧任务的
  `on_exit` 不会把新连接从表里摘掉

示例集合 `fixtures/protocols`：`ws-echo.yml`（两条消息，第一条 selected）、
`grpc-echo.yml`（unary，相对 `echo.proto`）、`echo.proto`（4 个方法覆盖四种流式类型）。

### 已实现

- **Rust 核心库**（`crates/bruno-core`）
  - OpenCollection YAML 数据模型（对齐 `@opencollection/types@0.15.0`，宽容解析）
  - 集合加载：递归扫描 `opencollection.yml` + `*.yml` + `folder.yml` + `environments/*.yml`
  - 变量插值（`{{var}}`，优先级 global < collection < environment < folder < request < runtime）
  - 声明式断言（`res.status` / `res.body.x` 路径 + 28 个操作符）
  - HTTP 执行引擎（reqwest + rustls，脚本 → 插值 → 认证 → 发送，digest 挑战重试）
  - `persist.rs`：保存请求时按映射合并回 YAML，保留未知键；`scripts.rs`：QuickJS 沙箱（64MB 内存上限）
  - `postman.rs` + `import.rs`：Postman Collection v2.0/2.1 → Bruno 内存集合 → OpenCollection YAML 目录
- **Tauri 2 后端**（`src-tauri`）
  - 与 Bruno 原版一致的 IPC 通道名，前端通过 `window.ipcRenderer` shim 零改动复用
  - 集合挂载 + 树事件一次性推送（`main:collection-opened` / `main:collection-tree-loaded`）
  - 默认工作区持久化（`settings.json` 的 `workspace_collections`），重启后侧栏自动恢复
  - 请求执行、文件保存、目录选择、最近集合、Scratch 集合目录
  - 单一路径入口 `paths.rs`，`BRUNO_RS_DATA_DIR` 可覆盖
- **前端**（`web/`，从 bruno-app 复制）
  - `src/ipc-shim.js`：Electron IPC 契约 → Tauri commands / events，未实现通道返回类型正确的空值
  - 保留全部 React 19 + Redux Toolkit + styled-components + CodeMirror UI

### Postman 导入

侧栏「Import Collection」→ 选 Postman 导出的 `.json` → 填目标目录 → Import。走完整 UI，
不需要命令行。后端做两件事：

1. `renderer:convert-postman-to-bruno`（`crates/bruno-core/src/postman.rs`）
   - item 树、header、query / path 参数（与 Bruno 官方一致：URL 保留 raw 里的 query，
     同时拆出 params 供参数表编辑；发送时 URL 已带 query 就不会重复追加）
   - body：raw(json/xml/text)、urlencoded、formdata(text/file)、binary file、graphql（转 JSON 文本）
   - auth：basic / bearer / apikey / digest / awsv4 / ntlm / oauth2(client_credentials 映射)
   - 脚本：`prerequest` → before-request、`test` → tests，**原样保留 `pm.*`**，由脚本运行时直接执行
     （不再翻译成 Bruno API；`pm.environment.set` / `pm.set` / `pm.expect` 等都能跑）
   - 无法映射的项进 `issues`，前端用现有 toast 提示
2. `renderer:import-collection`（`crates/bruno-core/src/import.rs`）
   - 在目标目录下建 `<集合名>/`，写 `opencollection.yml`、`folder.yml`、每个请求一个 `.yml`
   - 同名目录/请求自动加 `-2` 后缀；文件名只替换 Windows 非法字符，保留中文
   - 导入后立即挂载并推送 `main:collection-tree-loaded` + `main:workspace-config-updated`，侧栏直接出现

只支持导入成 YAML（`options.format` 被忽略）。Postman 脚本不再改写；未实现的沙箱能力
（如 `pm.sendRequest`、异步 `await`）仍会在 Tests 页签报脚本错误。

### 运行

```bash
# 依赖
cd web && npm install && npm run build && cd ..
cargo build --features custom-protocol

# 开发模式（前端 dev server + Tauri）
npm run dev:app

# 构建发布 exe（release 必须带 custom-protocol，否则前端加载 localhost:1422）
npm run build:app
```

启动后可用「打开集合」选择目录，或命令行直接传路径：

```bash
target/debug/bruno-rs.exe "C:/Users/DM/Documents/workspace/github/bruno-rs/fixtures/shop"
```

**单实例**：再次启动 exe 时，新进程只把命令行（含集合路径）转交给已运行实例，
把它的窗口提到前台后自己退出；已运行实例会顺手打开转交过来的集合。
回归脚本要同时跑多个隔离实例时，用 `BRUNO_RS_ALLOW_MULTI=1` 关掉这个保护。

示例集合：`fixtures/demo`（最小 GET）、`fixtures/shop`（嵌套文件夹 + POST JSON body）、
`fixtures/scripted`（脚本 / 断言 / multipart）、`fixtures/protocols`（WebSocket + gRPC）。

### 本地验证

```bash
node scripts/mock-server.mjs          # 127.0.0.1:18081 回显服务，不依赖外网
node scripts/ws-echo-server.mjs       # 127.0.0.1:18082 WebSocket echo（零依赖）

# 隔离数据目录 + CDP 启动应用（BRUNO_RS_ALLOW_MULTI 让它可以和日常实例并存）
BRUNO_RS_ALLOW_MULTI=1 \
BRUNO_RS_DATA_DIR=/tmp/brs-data \
WEBVIEW2_USER_DATA_FOLDER=/tmp/brs-wv \
WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9236 \
./target/debug/bruno-rs.exe fixtures/shop

node scripts/smoke.mjs                # UI 冒烟：侧栏树 → Send → 断言 200 + {"ok": true}
node scripts/verify-batch12.mjs       # 里程碑 3 全通道：CRUD / 环境 / 偏好 / Cookie / Runner / 导出 / 快照 / Git
node scripts/verify-batch3.mjs        # 里程碑 4：集合设置 / UI 快照 / ZIP 导入 / 工作区 / 长尾通道
node scripts/verify-m2.mjs            # 里程碑 2：脚本 → Tests 角标 → 保存/重载 → multipart
node scripts/verify-ws-grpc.mjs       # 里程碑 5：WS 连接/收发/断开 + gRPC 方法枚举/示例消息/错误事件（CDP 9244）
node scripts/verify-import.mjs        # Postman 导入（IPC 链路：转换 → 落盘 → 发请求）
node scripts/verify-quit-files.mjs    # 关闭确认 / 响应另存为 / 瞬时请求另存
node scripts/verify-oauth2.mjs        # OAuth2 授权码（回环回调 + PKCE）/ implicit / 取消 / 清缓存 / 发送复用
node scripts/verify-import-export.mjs # Postman 环境导入 / 环境导出 / 工作区 zip（自启应用，CDP 9245）
node scripts/verify-dotenv.mjs        # 集合/工作区 .env 编辑通道与 process.env（自启应用，CDP 9246）
node scripts/verify-import-ui.mjs     # Postman 导入（真实 UI：菜单 → 选文件 → Import → 发请求）
node scripts/probe-startup.mjs        # 启动期控制台错误（应为空）
node scripts/verify-i18n.mjs          # 界面中文化回归（无需启动应用，92 项）
cargo test -p bruno-core              # 126 个测试（81 单测 + 6 核心 + 4 dotenv + 21 集成 + 14 protocols）
                                     # 含 NTLMv2 / OAuth1 / EdgeGrid / OAuth2 签名与握手向量
```

`verify-ws-grpc.mjs`（36 项断言）前置：`node scripts/ws-echo-server.mjs` +
应用以 `--remote-debugging-port=9244` 启动（不传集合也可，脚本自己 `open-collection`
`fixtures/protocols`）。gRPC 侧不需要真实服务：用 proto 校验方法枚举与示例消息，
用不可达端口（`127.0.0.1:18083`）校验 `grpc:error` 的 code 14 与 `grpc:server-end-stream`。

`verify-m2.mjs` 会临时改写 `fixtures/scripted/scripted.yml` 的 URL 并在结束时还原；
它要求 `fixtures/scripted` 已经在侧栏打开（应用启动时用参数传入，或先调一次 `open-collection`）。
`verify-import*.mjs` 用系统临时目录做导入目标（可用 `IMPORT_LOCATION` 指定），不会污染 `fixtures/`。
`verify-batch12.mjs` 在系统临时目录里新建集合，改完即弃；它需要 mock server 与 CDP 实例
（`CDP_PORT` 默认 9240，`MOCK_URL` 默认 `http://127.0.0.1:18081`）。
`verify-batch3.mjs` 同样只用临时目录；它会临时改写 `fixtures/shop/opencollection.yml`（版本号与
`settings.security`）并在结束时还原。

除 `verify-ws-grpc.mjs`（9244）外，其余脚本都读 `CDP_PORT` 环境变量，可以指到同一个已启动实例上串跑，
例如 `CDP_PORT=9236 node scripts/verify-batch3.mjs`。

辅助脚本：`probe-state.mjs`（读 Redux）、`probe-events.mjs`（事件桥）、`click-row.mjs`（按文本点侧栏行）、
`probe-errors.mjs`（异常栈）、`diag-events.mjs`（事件诊断）。

### 应用数据目录

- Windows：`%APPDATA%/bruno-rs/`
- macOS：`~/Library/Application Support/bruno-rs/`
- Linux：`$XDG_DATA_HOME/bruno-rs/`
- 可用 `BRUNO_RS_DATA_DIR` 覆盖（隔离测试用）

### 实现要点（改代码前必读）

- **叶子请求不能带 `items` 键，文件夹不能带 `request` 键**。Bruno 前端判定：
  `isItemARequest = hasOwnProperty('request') && !items`、`isItemAFolder = !hasOwnProperty('request') && type === 'folder'`。
  所以 `TreeNode` 的 `items` / `request` / `settings` 都要 `skip_serializing_if`，文件夹默认值放 `root.request`。
- **`body.<mode>` 必须是字符串**（`json`/`text`/`xml`/`sparql`），前端直接把它当 CodeMirror 的 `value`；
  传对象会让 CodeMirror 把它当成 Doc 实例，报 `Cannot add property modeOption, object is not extensible`。
- **Windows `canonicalize()` 会加 `\\?\` 前缀**，必须剥掉再和前端比较路径，否则工作区匹配失败。
- **启动事件握手**：`renderer:ready` 只发 preferences；前端在 `useIpcEvents` 里注册完所有 `main:*` 监听后，
  下一个宏任务调 `renderer:app-ready`，后端此时才回推 `workspaces-ready` / `app-loaded` / `workspace-opened`。
  不要在后端写固定 sleep。
- **树事件可能早于集合进 Redux**：前端在 `main:collection-tree-loaded` 里按 `collectionUid` 轮询等待集合就位，
  就位后一次性灌树、标记 mounted、展开集合。不要在这里抢标签页焦点——`switchWorkspace` 随后会加
  Overview/Environments 工作区标签，抢焦点会变成竞态。
- **`web/dist` 改动后必须重新 `cargo build --features custom-protocol`**，exe 内嵌的是构建时的 dist。
- **UI auth 是嵌套形状** `{mode, [mode]: {...}}`，磁盘是 `{type, ...}`（inherit 是纯字符串）。
  唯一转换入口是 `persist::disk_auth_to_ui` / `persist::ui_auth_to_disk`；写成扁平形状会让认证表单空白、
  请求不带认证头（`apikey.placement` 还要在 `query` ↔ `queryparams` 之间映射）。
- **body 的磁盘 type ≠ UI mode**：`form-urlencoded`、`multipart-form`、`file`；写回时必须由
  `ui_body_to_disk` 映射，读入时由 `body_to_ui` 反向映射，否则保存一次就把 multipart 清空。
- **树节点的 uid 必须按路径稳定生成**（`ops::stable_uid`）。写成随机 uid 时，每次树刷新（含 CRUD、
  文件监听）都会让前端 `mergeTreeItems` 认不出旧节点，草稿和已打开标签页一起丢。
- **同一把 `Mutex` 不要持锁再调 `save_*`**：`save_cookies()` / `save_settings()` 内部会再锁一次，
  `std::sync::Mutex` 不可重入，表现为该命令永不返回（曾经让整个应用卡死）。
  需要落盘时先 `drop(guard)` 或把锁放进独立 `{}` 作用域。
- **`main:run-folder-event` 必须出现在 shim 的 `BRIDGED_EVENTS` 里**。它是 Runner 的唯一进度来源，
  漏桥接的表现是「Runner 跑完了但结果面板一片空白」。
- **`main:git-version` 这类启动事件要在 `app_ready` 里补推一次**：`renderer:ready` 阶段可能早于
  前端 `listen()` 注册完成，只发一次会丢。
- **Cookies 面板的数据形状是「按域名分组」**：`[{domain, cookies:[{key, value, path, expires(ms), ...}]}]`，
  字段名是 `key` 不是 `name`，`expires` 是毫秒时间戳。分组在 Rust 侧完成，前端只渲染。
- **保存只合并、不整份重写**：只覆盖 `info/http/runtime/settings`，保留未知键；settings 只回写非空且
  camelCase 的键，避免产生 `encode_url: null`。YAML 注释无法保留（serde_yml 无注释模型）。
- **脚本结果不进 response**：`sendNetworkRequest` 只透传固定字段。新增 `testResults` /
  `preRequestTestResults` / `postResponseTestResults` / `assertionResults` 时必须同步改
  `utils/network/index.js` 与 `responseReceived` reducer，否则后端算完也到不了 UI。
- **断言结果有两个消费方**：Tests 页签读 `status/lhsExpr/rhsExpr`，Assert 页签读 `passed`，两者都要输出。
- **集合变量有两种形状**：`collection.root.vars.req`（内存集合）与 `collection.root.request.vars.req`
  （`main:collection-tree-loaded` 的 payload）。`runner::collect_vars` 两种都要读，只读一种会让
  `{{baseUrl}}` 这类集合变量永远不插值（导入的 Postman 集合因此全挂）。
- **HTTP 引擎必须单独合并 `collection.globalEnvironmentVariables`**：前端把「当前选中的全局环境」的变量
  塞在这个键里（集合环境可以是 `undefined`），`collect_vars` 漏掉它时 `{{globalVar}}` 会原样留在 URL 中，
  URL 变成相对地址，reqwest 报 `builder error`——表现就是「随便点哪个请求发送都报 builder 错误」。
  层级必须是 `globalEnv < collection < environment < request < runtime`，与 `net::build_vars`（WS/gRPC）
  保持一致；同名变量由后层覆盖。
- **后端只读 `request` 就会丢掉用户刚改的一切（draft 陷阱，最坑的一个）**：前端把所有编辑
  先写进 `draft`，用户按 Ctrl+S 才回写 `request`/`root`——请求项是 `item.draft.request`
  （draft 是整份 item 的克隆），文件夹是 `folder.draft`（root 形状），集合是 `collection.draft.root`。
  后端直接读 `item.request` 拿到的是「上一次保存的旧值」，表现是「认证方式已切成 Bearer、token 也填了，
  发出去却没有 Authorization」（basic/apikey/digest 全都一样），改 header / body / query / 请求级变量
  同样不生效；还会连带影响 inherit 解析（`draft` 里的祖先认证读不到）。
  `runner::merge_draft` 在 `execute_request` 入口把 item 与 collection（含祖先文件夹）的 draft 浅合并一次，
  之后所有逻辑只看「当前生效」结构；WS/gRPC 侧 `ws.rs` / `grpc.rs` 本来就自己取 `draft`，行为保持一致。
- **`auth: inherit` 后端必须自己解析**：前端 `utils/auth.js` 只负责「界面显示继承自哪个层级」，
  真正发请求的 `runner` 拿到的是 `{mode:"inherit"}`。不解析就会出现「界面显示继承的 Bearer Token，
  实际请求不带 Authorization，服务端 401」，且 Timeline / 网络面板因为没有这个头而显示「无请求头」。
  `runner::resolve_inherited_auth` 按 uid 在 `collection.items` 里找到祖先链，由深到浅取第一个
  声明了具体认证（非 `none`/`inherit`）的**文件夹**，都没有才回落 `collection.root.request.auth`
  ——与前端 `getEffectiveAuthSource` 语义一致，文件夹节点读 `root.request.auth`、请求节点读 `request.auth`。
  注意 inherit 解析要在 `merge_draft` **之后**做，否则读到的还是未编辑前的祖先认证。
- **reqwest 错误别用 `e.to_string()`**：它的 Display 只有 `builder error`，真正原因在 source 链
  （相对 URL / 非法 header / 证书域名不匹配）。`error_response` 里用 `format!("{e:#}")` 输出完整链。
- **导入必须复用 `persist::save_request_file`**：它同时负责 body/auth/runtime/settings 的映射；
  自写 YAML 拼接会漏掉脚本、断言与 multipart，并可能写出 `null`。
  另外导入产出的 item 同样要满足「文件夹无 `request`、请求无 `items`」，否则侧栏只显示一行。
- **环境导入要先区分文件类型**：Postman 集合也有 `info.name` 却没有 `info.type`，
  `detectEnvironmentFormat` 漏判会把它丢给 Bruno 环境校验，报出误导性的
  `Invalid environment: missing or invalid name`。已增加 `collection` 分支并给出明确提示；
  环境名缺失时再从 `*.postman_environment.json` 文件名兜底。
- **持锁期间不许调用会再次加锁的方法**。`mount_collection` 里写成
  `state.collections.lock().unwrap().get(uid).cloned().or_else(|| state.mount(..))` 时，
  `mount()` 内部会再锁 `collections` → 自死锁，表现是「点集合永远转圈、应用半死」。
  正确写法是先 `let cached = { let g = state.collections.lock().unwrap(); g.get(&uid).cloned() };`，
  离开作用域后再决定是否 `mount`。
- **`main:workspace-config-updated` 的 payload 是三元组** `(workspacePath, workspaceUid, workspaceConfig)`，
  且 uid/path 必须是**当前激活工作区**的。前端 `workspaceConfigUpdatedEvent` 会用自己 Redux 里的
  `activeWorkspace.uid` 做比对，不一致就直接丢弃（表现是「改了 remote/集合列表但侧栏没反应」）。
  统一入口：`commands::emit_workspace_config(app, state)`，不要再手拼。
- **`main:workspace-opened` 里只有 `workspaceConfig.type === 'default'` 才会触发 `switchWorkspace`**。
  启动恢复时要把「当前激活的那条」的 `type` 强制成 `default`，否则前端只更新列表不切过去。
  另外 `startupWorkspaceRestorePending` 由 `main:workspaces-ready` 清除，顺序不能颠倒。
- **非默认工作区不自动收录打开的集合**。`state.remember()` 只对默认工作区生效；否则「切到工作区 B 后
  打开集合 A 的文件」会把 A 静默写进 B 的 `workspace.yml`。显式收录只走 `add_collection_to_workspace`。
- **`MenuDropdown` 的菜单项 DOM 是 `data-testid="<父 testId>-<item.id>"`**（`role="menuitem"` 只在开启
  键盘导航后才出现）。新增菜单项必须给 `id` 才能被自动化定位；脚本里打开菜单要
  连发 `pointerdown/mousedown/pointerup/mouseup/click`（tippy 只认 pointer 系列事件）。
- **界面中文化的 `PHRASES` 键必须是原始英文串**，不能写已经被逐词翻过的中英混排结果
  （例如要写 `SSL/TLS Certificate Verification`，不能写 `SSL/TLS 证书 Verification`），
  否则精确匹配永远不命中。
- **`translateDom.js` 的 `walk(root)` 必须先 `handleElement(root)`**：`TreeWalker` 从 root 的第一个
  子节点开始，动态插入的按钮自身的 `title` 会被漏掉（曾导致「More actions」一直不翻）。
- **带数量的整句走 `COUNT_PATTERNS`**：`9 requests in collection` / `0 collection environments`
  这类数字与文字同处一个文本节点的句子，靠逐词表只会得到「9 请求 in 集合」。
  React 拆出的尾部复数 `s` 由 `handleTextNode` 在前一节点已是中文时吞掉，不影响性能面板的 `0s`。
- **翻译层不能把缓存原文当成 React 的最新值**：React 会复用文本节点（例如认证方式从
  `No Auth` 改成 `Basic Auth`），若 `handleTextNode` 继续用 `sourceOf` 里的旧原文，
  MutationObserver 会把刚更新的内容又写回旧译文，表现为「选了认证方式但不立即更新，
  切到别的页面再回来才变」。当前 DOM 内容与上次写入的译文不同时，必须以当前内容为新原文；
  `handleElement` 的属性翻译同理。
- **翻译层必须放过数据型文本**：域名（`token.sensenova.cn`）、IP、URL 路径、文件路径
  （`C:/opt/.../collection`）都会被逐词表命中（`token` → 令牌、`collection` → 集合），
  看起来像「域名/路径被改了」。`translateString` 在这些形状上直接返回原文，`byWords` 另外跳过
  夹在 `字母.字母` 之间的词；`request` 单复数只在紧跟数字时才当量词（「个请求」），
  时间线徽标里的 `request` 仍翻「请求」。
- **WS / gRPC 的 `payload.request` 是整个 item**（可能带 `draft`），真正的请求细节在
  `item.draft.request` / `item.request`，连接 id 用 `item.uid`。直接把它当 request 读 `request.url`
  会永远拿到空值（前端 `startWsConnection` 传的就是 `item.draft || item`）。
- **`renderer:ws:send-message` 的第三个参数是整条消息对象**（`{name, content, type, selected}`），
  不是裸字符串。直接 `serde_json::to_string` 会把 JSON 外壳一起发出去（对端收到的是
  `{"name":...,"content":...}`）；必须取 `.content`，并按 `.type` 决定文本还是二进制帧。
  同理 `renderer:ws:queue-message` 的 `selectedMessageIndex` 从 0 开始，指向 `body.ws[i]`。
- **`connections-changed` 的 payload 必须是 `[ids]`**（只含一个元素的数组）：shim 的 `on` 桥接会
  `handler(...payload)` 展开数组，直接发 `ids` 会变成多个实参。
- **主动断开也要发 `main:ws:close`**：前端靠 close 事件把状态条从 DISCONNECTING 收尾；
  服务端先关或读流异常结束时补一条 `code: 1006`，不要让 UI 停在中间态。
- **同一 requestId 重连时 hub 先关旧连接**，并用自增代号判断 `on_exit` 是否属于当前连接：
  否则旧任务的 `on_exit` 会把新连接从注册表里摘掉（表现：连上了但 `send-message` 一直 false）。
- **WS / gRPC 落盘必须写 `websocket:` / `grpc:` 段**，`info.type` 分别是 `websocket` / `grpc`；
  写进 `http:` 或只改 `info.type`，重新打开会退化成 HTTP 请求（前端按 `info.type` 选面板）。
- **集合 Runner 只跑 `http-request` / `graphql-request`**：WS / gRPC 是长连接，批量跑会挂住。

### 无边框窗口（Windows 自绘标题栏）

- `tauri.conf.json` 里 `decorations: false`，macOS 在 `lib.rs` 的 setup 中
  `set_decorations(true)` 把系统红绿灯还回去。
- 拖动只能靠 `data-tauri-drag-region`，**CSS 的 `-webkit-app-region: drag` 在 WebView2 不生效**。
  且值必须是 `deep`：裸 attr 只在「事件目标正好是该元素」时触发，点在子元素上不拖动。
  `deep` 模式下 Tauri 仍会跳过 button/link/input 等可点击元素，所以工具栏按钮正常。
- 可点击但不是 `<button>` 的触发器（如标题栏的工作区下拉 `.workspace-name-container`）
  必须标 `data-tauri-drag-region="false"`，否则点击会变成拖窗。
- 去掉系统标题栏后**四边缩放不用自己实现**：tao 在 `WM_NCHITTEST` 里已经按
  `SM_CXFRAME/CYFRAME` 给了 HTLEFT/HTRIGHT/HTTOP/HTBOTTOM，不要再叠一层透明热区。
- 最大化/还原图标要由后端驱动：`lib.rs` 监听 `WindowEvent::Resized`，比对
  `is_maximized` / `is_fullscreen` 变化后 emit `main:window-maximized|window-unmaximized`、
  `main:enter-full-screen|leave-full-screen`，这四个事件已在 shim 的 `BRIDGED_EVENTS` 里。

### 顶部菜单栏

- 标题栏常驻「文件 / 编辑 / 视图 / 帮助」四个文字项（`AppMenu` 里的 `menus` 数组），
  每项是一个受控 `MenuDropdown`（`opened={openId === id}` + `onChange`），
  同一时间只允许一个展开，已展开时鼠标划过其它项直接切换，←/→ 也能切换。
- 菜单项文案与 `App.handleMenuAction()` 无关：这里走 IPC（`renderer:open-collection`、
  `renderer:open-preferences` …），改菜单只改 `AppMenu/index.js` 的 `menus`。
- 触发器必须是 `<button>`：可点击元素会被 `data-tauri-drag-region="deep"` 自动跳过，
  换成 div 点击就会变成拖窗。

### 关闭确认（未保存的改动）

- 窗口的 `CloseRequested` 由 Rust 拦下（`api.prevent_close()`）并 emit
  `main:start-quit-flow`；前端 `ConfirmAppClose` 据此弹「未保存的改动」，
  用户选「保存 / 不保存」后调 `main:complete-quit-flow` 真正 `app.exit(0)`。
- **不设「连点两次直接退出」的逃生口**：那会绕过确认丢草稿，而确认框盖住窗口时
  前端本来也点不到自绘标题栏的关闭按钮。
- 只有前端握手（`renderer:app-ready`）之前才直接放行关闭；否则启动中 JS 一挂窗口就关不掉。
  该状态存在 `AppState::ui_ready`。
- 标题栏「文件 → 退出」走的是 `renderer:window-close` → `window.close()`，与点 X、Alt+F4 同一条路径。

### 响应另存为 / 瞬时请求另存

- `renderer:save-response-to-file`：文件名按 `content-disposition` → URL 末段 →
  `content-type` 扩展名 → `response.txt` 的顺序推导，写的是 `dataBuffer` 解码后的原始字节。
  「直接给路径」（`targetPath`）用于回归脚本跳过系统保存对话框。
  Runner 历史的响应体存在 SQLite 里（未实现），这类响应会明确报「响应体不可用」。
- `renderer:save-transient-request`：目标文件还不存在，所以用 `bruno_core::request_yaml`
  直接生成 YAML（不走 `save_request_file` 的读-合并-写）；同名自动加 `-1/-2` 后缀，
  返回**相对** pathname（`load_request` 的索引键是相对路径）。
- Scratch 集合只走 `renderer:add-collection-watcher`：这条通道现在会真正 `mount`
  （`remember=false`，不进最近打开列表）并 `adopt_uid` 成前端算出的 uid，
  否则后端不认这个集合，`renderer:new-request` 会报「路径不属于任何已打开集合」。

### 单实例

- `tauri-plugin-single-instance` 必须**第一个**注册（在 dialog/opener 之前）。
- 第二个进程不会进 `Builder::run`：它把 `argv` + `cwd` 通过 `WM_COPYDATA` 交给第一个实例
  （插件已替它调 `AllowSetForegroundWindow`，所以回调里的 `set_focus` 能生效），然后退出码 0。
- 回调里 `unminimize → show → set_focus`，Windows 再短暂 `set_always_on_top(true)` 200ms 兜底；
  带集合路径启动时 emit `main:startup-open-collection`，前端转成 `renderer:open-collection`。
- 互斥体名是 `tauri.conf.json` 的 `identifier`（`app.brunors.desktop-sim`），**与数据目录无关**：
  测试时多个隔离实例必须加 `BRUNO_RS_ALLOW_MULTI=1`，否则第二个实例会直接退出。

### 已知范围（尚未覆盖）

- **脚本**：HTTP 的 pre-request / tests / after-response，WS 的 before-connect /
  before-message-send / after-message-receive，以及 gRPC 的四个生命周期钩子均已接入同一套
  QuickJS 引擎，提供 Postman `pm.*` 兼容子集与旧版 `postman.*`；但不做真正的 Postman SDK
  全量复刻：无 `require` / `Buffer` / 异步 `await`；`pm.sendRequest`、`bru.runRequest`、
  `bru.sendRequest` 未实现。每段脚本是独立 Context，跨钩子传值请用 `bru.setVar` / `bru.getVar`。
  脚本错误通过 `main:ws:script-error` / `grpc:script-error` 推送，不中断连接。
- **认证**：OAuth1 的 RSA-SHA1/256/512 签名未实现（需私钥解析，会给出明确报错，HMAC 系列可用）；
  NTLM 只做 NTLMv2 用户名/密码，不支持 NTLMv1 / 会话密钥 / 证书；NTLM 依赖 reqwest 复用同一条连接，
  个别只在单连接内保持挑战的服务端可能需要重试；WS / gRPC 只支持 basic/bearer/apikey/wsse/oauth2
  （OAuth1 / EdgeGrid 签名要 URL 与 body，未接；OAuth2 在 WS / gRPC 下只走
  client_credentials / password，授权码与 implicit 需先用 HTTP 请求取 Token）；AWSv4 的 multipart 请求体使用 `UNSIGNED-PAYLOAD`。
- **请求体**：GraphQL body 会插值后作为 JSON 发送；file 请求体多选时按 multipart 发送，
  单选仍保留原始字节。二进制编辑器 / 超大文件流式上传未做。
- **导入**：支持 Postman 集合（`.json`）、Postman 环境文件（`.postman_environment.json`）
  与 Bruno / OpenCollection 集合 zip；Insomnia / OpenAPI / WSDL 导入未接；
  `preserveScripts` 选项被忽略（脚本始终原样保留）。
- **Cookie**：`SameSite` 只存不发；不带 `Path` 的 cookie 默认按 `/` 处理；不做 public-suffix 校验。
- **文件监听**：轮询（0.7s）而非 inotify，超大集合（上万文件）会偏耗 CPU；工作区目录（`workspace.yml`）未监听。
- **WebSocket / gRPC**：连接、收发、断开、方法枚举、示例消息、脚本与断言都已接上；
  两者与 HTTP 共用全局/集合级代理（含 bypass）及自定义 CA / 跳过校验设置，客户端证书目前只用于 HTTP。
  WS 的断言推 `main:ws:test-results`，gRPC 的断言推 `grpc:test-results`，都带 `scriptType` /
  `messageIndex`。WS 消息类型沿用前端的 `text` / `json` / `xml`，没有二进制编辑器：收到的二进制帧
  按 UTF-8 宽松解码显示，另给 `messageHexdump`（与原版 Electron 行为一致）。
- 长尾子系统：Mock Server、终端；API Spec / WSDL / GraphQL schema 拉取；
  瞬态请求（transient request）、跨格式移动、`file-index` 数据层。这些前端有入口但后端通道未接。
- **明确不做**：OpenAPI 同步（`renderer:openapi-sync-*`）与 AI 相关（`renderer:ai-*`、AI 聊天面板）。
- **工作区**：创建 / 打开 / 改名 / 关闭 / 文档 / 环境导入可用；「导出工作区 zip」会带上工作区内集合内容，
  登记在工作区目录之外的集合挂到 `collections/<name>`；环境可单独导出为 JSON。
  集合跨工作区共享时，移除只影响当前工作区（这正是预期，但 UI 上没有提示）
- **Git**：只有「克隆仓库」与侧栏的 connect / update / disconnect；不做 diff / commit / push / pull。
- **快照**：标签页 / 选中环境 / 侧栏宽度可恢复；窗口位置与 DevTools 内页签位置未持久化
- 启动仍采用「上次激活的工作区 + 其集合按快照恢复标签页」，未做「恢复上次滚动位置」
- CLI（`bru run`）后置

### IPC 契约（shim 映射）

| Bruno 通道 | Tauri command |
|---|---|
| `renderer:ready` / `renderer:app-ready` | `renderer_ready` / `app_ready` |
| `renderer:get-collection-security-config` | `get_collection_security_config` |
| `renderer:browse-directory` | `browse_directory` |
| `renderer:open-collection` / `renderer:mount-collection` | `open_collection` / `mount_collection` |
| `renderer:open-multiple-collections` | `open_multiple_collections` |
| `renderer:load-workspace-collections` | `load_workspace_collections` |
| `renderer:add-collection-to-workspace` | `add_collection_to_workspace` |
| `renderer:mount-workspace-scratch` | `mount_workspace_scratch` |
| `renderer:load-request` / `renderer:save-request` | `load_request` / `save_request` |
| `renderer:fetch-oauth2-credentials` / `refresh-oauth2-credentials` | `fetch_oauth2_credentials` / `refresh_oauth2_credentials` |
| `clear-oauth2-cache` / `renderer:is-oauth2-authorization-request-in-progress` / `renderer:cancel-oauth2-authorization-request` | `clear_oauth2_cache` / `oauth2_authorization_in_progress` / `cancel_oauth2_authorization` |
| `renderer:convert-postman-to-bruno` | `convert_postman_to_bruno` |
| `renderer:import-collection` | `import_collection` |
| `send-http-request` / `cancel-http-request` | `send_http_request` / `cancel_http_request` |
| `renderer:new-request` / `new-folder` / `delete-item` / `move-item` | `new_request` / `new_folder` / `delete_item` / `move_item` |
| `renderer:rename-item-name` / `rename-item-filename` / `resequence-items` | 同名 command |
| `renderer:create-collection` / `clone-collection` / `clone-folder` / `rename-collection` | 同名 command |
| `renderer:remove-collection` / `remove-collection-from-workspace` | 同名 command |
| `renderer:save-collection-root` / `save-folder-root` / `save-file` | 同名 command |
| `renderer:create-environment` / `save-environment` / `delete-environment` | 同名 command |
| `renderer:rename-environment` / `update-environment-color` / `save-environment-extends` | 同名 command |
| 工作区 / 全局环境通道 | `commands/env.rs` 内同名 command |
| `renderer:add-cookie` / `modify-cookie` / `delete-cookie` / `delete-cookies-for-domain` | `commands/cookie.rs` |
| `renderer:get-parsed-cookie` / `create-cookie-string` | `get_parsed_cookie` / `create_cookie_string` |
| `renderer:get-preferences` / `save-preferences` | 同名 command |
| `renderer:open-preferences` | `open_preferences`（回推 `main:open-preferences`） |
| `renderer:snapshot:*` | `snapshot_get` / `snapshot_save` / `snapshot_clear` / `snapshot_get_tabs` |
| `renderer:snapshot:get-collection` / `-get-sidebar` | `snapshot_get_collection` / `snapshot_get_sidebar` |
| `renderer:update-ui-state-snapshot` | `snapshot_update_ui_state` |
| `renderer:theme-change` | `theme_change` |
| `renderer:get-system-proxy-variables` / `refresh-system-proxy` | 同名 command |
| `renderer:refresh-pac-cache` / `clear-http-https-agent-cache` | 同名 command |
| `renderer:run-collection-folder` | `run_collection_folder` |
| `renderer:export-collection-zip` / `-yaml` / `-postman` / `export-environment` / `export-workspace` | 同名 command |
| `renderer:clone-git-repository` / `list-remote-branches-for-url` / `get-collection-git-remote-url` | 同名 command |
| `renderer:connect-collection-to-git` / `disconnect-collection-from-git` | 同名 command |
| `renderer:add-collection-watcher` / `start-workspace-watcher` | `add_collection_watcher` / `start_workspace_watcher` |
| `renderer:exists-sync` / `resolve-path` | `exists_sync` / `resolve_path` |
| `renderer:update-bruno-config` | `update_bruno_config` |
| `renderer:get-collection-workspaces` / `set-collection-workspace` | 同名 command |
| `renderer:ensure-collections-folder` / `find-unique-folder-name` | 同名 command |
| `renderer:is-bruno-collection-zip` / `import-collection-zip` | 同名 command |
| `renderer:create-workspace` / `open-workspace` / `open-workspace-dialog` | 同名 command |
| `renderer:rename-workspace` / `close-workspace` / `save-workspace-docs` | 同名 command |
| `renderer:import-workspace` / `import-workspace-environment` | 同名 command |
| `renderer:get-last-opened-workspaces` | `load_last_opened_workspaces` |
| `renderer:save-collection-security-config` | `save_collection_security_config` |
| `renderer:load-large-request` / `-via-worker` | 都转 `load_request` |
| `renderer:ws:start-connection` / `queue-message` / `send-message` | `commands/ws.rs` 同名 command（`ws_start_connection` 等） |
| `renderer:ws:close-connection` / `connection-status` / `is-connection-active` | `ws_close_connection` / `ws_connection_status` / `ws_is_connection_active` |
| `grpc:start-connection` / `send-message` / `cancel` / `end` | `commands/grpc.rs` 同名 command |
| `grpc:cancel-request` / `end-request` / `is-connection-active` | `grpc_cancel_request` / `grpc_end_request` / `grpc_is_connection_active` |
| `grpc:load-methods-proto` / `load-methods-reflection` | 同名 command |
| `grpc:generate-sample-message` / `generate-grpcurl` | 同名 command |

主→渲染事件名完全一致：`main:collection-opened`、`main:collection-tree-loaded`、`main:load-preferences`、
`main:open-preferences`、`main:workspace-opened`、`main:workspace-config-updated`、`main:app-loaded`、
`main:hydrate-app-with-ui-state-snapshot`。

WS / gRPC 的事件同样沿用原版名字。payload 统一是三元组数组 `[requestId, collectionUid, eventData]`
（shim 会展开成 `handler(requestId, collectionUid, eventData)`），`requestId` 就是 `item.uid`：

- WS 实发：`main:ws:connecting`、`main:ws:open`、`main:ws:upgrade`、`main:ws:request`、`main:ws:message`、
  `main:ws:error`、`main:ws:disconnecting`、`main:ws:close`、`main:ws:connections-changed`。
  前端还监听 `main:ws:redirect`（原版用于 HTTP 升级跳转），本实现不发。
- gRPC 实发：`grpc:request`、`grpc:message`、`grpc:response`、`grpc:metadata`、`grpc:status`、`grpc:error`、
  `grpc:server-end-stream`、`grpc:connections-changed`，以及脚本相关的 `grpc:script-error`、
  `grpc:test-results`（带 `scriptType` / `messageIndex`）。前端还监听 `grpc:server-cancel-stream`，
  本实现不发（客户端取消流未接）。注意 `grpc:before-call-start` 这类名字是**磁盘上的脚本钩子键**，
  不是事件。
- `main:ws:connections-changed` 与 `grpc:connections-changed` 的 payload 是**只含一个元素的数组**
  `[[id, ...]]`，前端 `updateActiveConnectionsInStore` 直接把它当活动连接 id 列表用，包错层级侧栏状态不刷新。

## License

MIT
