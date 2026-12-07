/**
 * 菜单与偏好设置共用的缩放换算。
 *
 * 缩放比例以 `preferences.display.zoomPercentage` 为唯一真源（50–150），
 * 应用时走 `renderer:set-zoom-level`，传的是**真实倍率**（130 → 1.3）：
 * Rust 侧 macOS 用 WKWebView 的 pageZoom，Windows 用 CSS zoom，两者都吃倍率。
 * 注意不要用 `@usebruno/common` 的 `percentageToZoomLevel`——它返回的是
 * Electron 的对数 zoomLevel（130 → 1.44），当倍率用会把界面缩到 52%。
 */
export const ZOOM_MIN = 50;
export const ZOOM_MAX = 150;
export const ZOOM_STEP = 10;
export const DEFAULT_ZOOM = 100;

export const currentZoomPercentage = (preferences) => preferences?.display?.zoomPercentage ?? DEFAULT_ZOOM;

/** action 与菜单项 id 一致：zoom-in / zoom-out / reset-zoom */
export const nextZoomPercentage = (current, action) => {
  if (action === 'zoom-in') return Math.min(ZOOM_MAX, current + ZOOM_STEP);
  if (action === 'zoom-out') return Math.max(ZOOM_MIN, current - ZOOM_STEP);
  return DEFAULT_ZOOM;
};

export const percentageToScale = (percentage) => percentage / 100;

export const applyZoomPercentage = (percentage) => {
  window.ipcRenderer?.invoke('renderer:set-zoom-level', percentageToScale(percentage));
};

export const withZoomPercentage = (preferences, percentage) => ({
  ...preferences,
  display: { ...(preferences?.display || {}), zoomPercentage: percentage }
});
