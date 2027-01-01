import React, { useState, useEffect } from 'react';
import { useDispatch } from 'react-redux';
import SaveRequestsModal from './SaveRequestsModal';
import { isElectron } from 'utils/common/platform';
import { QUIT_REQUEST_EVENT } from './quitRequest';

const ConfirmAppClose = () => {
  const { ipcRenderer } = window;
  const [showConfirmClose, setShowConfirmClose] = useState(false);
  const dispatch = useDispatch();

  useEffect(() => {
    if (!isElectron()) {
      return;
    }

    const openQuitConfirm = () => setShowConfirmClose(true);
    const clearListener = ipcRenderer.on('main:start-quit-flow', openQuitConfirm);
    // macOS 菜单快捷键的前端兜底（见 useIpcEvents 的 keydown）也从这里进入同一条退出流程
    window.addEventListener(QUIT_REQUEST_EVENT, openQuitConfirm);

    return () => {
      clearListener();
      window.removeEventListener(QUIT_REQUEST_EVENT, openQuitConfirm);
    };
  }, [isElectron, ipcRenderer, dispatch, setShowConfirmClose]);

  if (!showConfirmClose) {
    return null;
  }

  return <SaveRequestsModal onClose={() => setShowConfirmClose(false)} />;
};

export default ConfirmAppClose;
