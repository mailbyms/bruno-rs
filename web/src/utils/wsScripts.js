// WebSocket 脚本钩子。
//
// 字段名是 `request.script.<hook>` 里的键；`scriptType` 与后端
// `bruno_core::ws::WsScripts` 的 script type 逐字一致（也会作为事件里的
// `scriptType` 和脚本编辑器的错误 phase 出现），改名要两边一起改。
export const WS_SCRIPT_TYPES = {
  beforeConnect: 'before-connect',
  beforeMessageSend: 'before-message-send',
  afterMessageReceive: 'after-message-receive'
};

export const WS_SCRIPT_KEYS = Object.keys(WS_SCRIPT_TYPES);

export const isWsScriptHook = (hook) => WS_SCRIPT_KEYS.includes(hook);
