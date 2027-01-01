import { isMacOS } from 'utils/common/platform';

const modifier = isMacOS() ? '⌘' : 'Ctrl+';

export const TEXT_CONTEXT_SHORTCUTS = {
  undo: `${modifier}Z`,
  cut: `${modifier}X`,
  copy: `${modifier}C`,
  paste: `${modifier}V`,
  selectAll: `${modifier}A`
};

export const readSystemClipboard = () =>
  window.ipcRenderer?.invoke('renderer:clipboard-read-text').catch(() => '');

export const writeSystemClipboard = (text) =>
  window.ipcRenderer?.invoke('renderer:clipboard-write-text', text).catch(() => false);

const getEditorRange = (selection) => {
  const { editor } = selection;
  if (!editor || typeof editor.getCursor !== 'function' || typeof editor.getRange !== 'function') {
    return null;
  }

  const from = editor.getCursor('from');
  const to = editor.getCursor('to');
  const text = editor.getRange(from, to);
  if (!text) return null;

  return { from, to, text };
};

const getSelectionRange = (selection) =>
  getEditorRange(selection) ||
  (selection.from && selection.to && selection.text
    ? { from: selection.from, to: selection.to, text: selection.text }
    : null);

/**
 * 执行右键文本菜单的标准编辑动作。
 * selection 来自 SetAsVariableProvider，包含 CodeMirror 实例或 DOM 选区上下文。
 */
export const runTextAction = async (action, selection) => {
  const { editor, editable, container, text } = selection || {};

  switch (action) {
    case 'undo':
      if (editable) editor?.undo?.();
      return;

    case 'copy': {
      const range = getSelectionRange(selection);
      const value = range?.text || text || '';
      if (value) await writeSystemClipboard(value);
      return;
    }

    case 'cut': {
      const range = getSelectionRange(selection);
      if (!editable || !editor || !range) return;
      await writeSystemClipboard(range.text);
      editor.replaceRange('', range.from, range.to, 'cut');
      editor.focus?.();
      return;
    }

    case 'paste': {
      if (!editable || !editor) return;
      // 菜单关闭会释放选区，先把插入位置读出来再等待剪贴板返回
      const range = getEditorRange(selection) || {
        from: editor.getCursor?.(),
        to: editor.getCursor?.()
      };
      const value = await readSystemClipboard();
      if (!value) return;
      if (range?.from && range?.to && typeof editor.replaceRange === 'function') {
        editor.replaceRange(value, range.from, range.to, 'paste');
      } else {
        editor.replaceSelection?.(value, 'around', 'paste');
      }
      editor.focus?.();
      return;
    }

    case 'delete': {
      const range = getSelectionRange(selection);
      if (!editable || !editor || !range) return;
      editor.replaceRange('', range.from, range.to, '+delete');
      editor.focus?.();
      return;
    }

    case 'selectAll': {
      if (editor) {
        editor.execCommand?.('selectAll');
        editor.focus?.();
      } else if (container) {
        const domRange = document.createRange();
        domRange.selectNodeContents(container);
        const domSelection = window.getSelection();
        domSelection?.removeAllRanges();
        domSelection?.addRange(domRange);
      }
      return;
    }

    default:
      return;
  }
};
