// 请求退出应用（走「未保存的改动」确认流程）。
// 正常由主进程推送 main:start-quit-flow（窗口关闭按钮 / Alt+F4 / macOS 菜单退出），
// macOS 菜单快捷键失效时由前端键盘兜底触发同一个 DOM 事件，汇入同一条退出流程。
export const QUIT_REQUEST_EVENT = 'bruno:request-quit';

export const requestQuit = () => {
  window.dispatchEvent(new CustomEvent(QUIT_REQUEST_EVENT));
};
