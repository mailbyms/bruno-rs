# Bruno RS

用 Rust + Tauri 2 重写 Bruno API 客户端：保留 Bruno 的 React 前端，用 Rust 实现全部后端逻辑。
**仅支持 OpenCollection YAML 集合格式**（不读 `.bru` / `bruno.json`）。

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

# 构建 dmg
npm run build:installer
```
