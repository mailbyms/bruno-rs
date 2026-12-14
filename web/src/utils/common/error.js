import toast from 'react-hot-toast';

// levels: 'warning, error'
export class BrunoError extends Error {
  constructor(message, level) {
    super(message);
    this.name = 'BrunoError';
    this.level = level || 'error';
  }
}

export const parseError = (error, defaultErrorMsg = 'An error occurred') => {
  if (error instanceof BrunoError) {
    return error.message;
  }

  return error.message ? error.message : defaultErrorMsg;
};

export const toastError = (error, defaultErrorMsg = 'An error occurred') => {
  let errorMsg = parseError(error, defaultErrorMsg);

  if (error instanceof BrunoError) {
    if (error.level === 'warning') {
      return toast(errorMsg, {
        icon: '⚠️',
        duration: 3000
      });
    }
    return toast.error(errorMsg, {
      duration: 3000
    });
  }

  return toast.error(errorMsg);
};

export function formatIpcError(error) {
  if (!(error instanceof Error)) return error;
  if (!error?.message) return ''; // Avoid returning `null` or `undefined`
  // https://github.com/electron/electron/blob/659e79fc08c6ffc2f7506dd1358918d97d240147/lib/renderer/api/ipc-renderer.ts#L24-L30
  // There is no other way to get rid of this error prefix as of now.
  return error.message.replace(/^Error invoking remote method '.+?': (Error: )?/, '');
}

/**
 * 取一条可展示的错误文案。
 * Tauri 的 invoke 失败时 reject 的是**字符串**（不是 Error），所以 `err.message` 会是
 * undefined，界面上只会弹出一个空白 toast——用户看到的就是「点了没反应」。
 */
export function getErrorMessage(error, defaultErrorMsg = 'An error occurred') {
  if (typeof error === 'string' && error.trim()) return error;
  if (error && typeof error.message === 'string' && error.message.trim()) return error.message;
  return defaultErrorMsg;
}
