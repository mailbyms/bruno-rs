import React, { useEffect, useState } from 'react';
import toast from 'react-hot-toast';
import Modal from 'components/Modal';
import { useDispatch, useSelector } from 'react-redux';
import { IconAlertTriangle } from '@tabler/icons';
import { removeCollectionFromWorkspaceAction } from 'providers/ReduxStore/slices/workspaces/actions';
import { findCollectionByUid } from 'utils/collections/index';
import { getErrorMessage } from 'utils/common/error';
import StyledWrapper from './StyledWrapper';

const DeleteCollection = ({ onClose, collection: collectionProp, collectionUid, workspaceUid }) => {
  const dispatch = useDispatch();
  const [confirmText, setConfirmText] = useState('');
  const [existsOnDisk, setExistsOnDisk] = useState(true);
  const storeCollection = useSelector((state) => findCollectionByUid(state.collections.collections, collectionUid));
  // 未挂载 / 路径失效的集合不在 Redux 里，调用方直接把工作区条目传进来
  const collection = collectionProp || storeCollection;
  const workspace = useSelector((state) => state.workspaces.workspaces.find((w) => w.uid === workspaceUid));

  const isConfirmed = confirmText.toLowerCase() === 'delete';
  const pathname = collection?.pathname;

  useEffect(() => {
    if (!pathname) {
      return;
    }
    const { ipcRenderer } = window;
    ipcRenderer
      .invoke('renderer:exists-sync', pathname)
      .then((exists) => setExistsOnDisk(Boolean(exists)))
      .catch(() => setExistsOnDisk(false));
  }, [pathname]);

  const onConfirm = async () => {
    if (!collection || !workspace) {
      toast.error('Collection or workspace not found');
      onClose();
      return;
    }

    try {
      // 目录已经不在时只清记录：让 deleteFiles=false 走「移除条目」分支，
      // 否则后端会因为找不到 opencollection.yml 静默跳过删除，看起来像没反应。
      await dispatch(
        removeCollectionFromWorkspaceAction(workspace.uid, collection.pathname, { deleteFiles: existsOnDisk })
      );
      toast.success(
        existsOnDisk
          ? `Deleted "${collection.name}" collection`
          : `Removed "${collection.name}" from the workspace (folder no longer exists)`
      );
      onClose();
    } catch (error) {
      console.error('Error deleting collection:', error);
      toast.error(getErrorMessage(error) || 'An error occurred while deleting the collection');
    }
  };

  if (!collection) {
    return null;
  }

  return (
    <StyledWrapper>
      <Modal
        size="sm"
        title={existsOnDisk ? 'Delete Collection' : 'Remove Collection'}
        confirmText={existsOnDisk ? 'Delete' : 'Remove'}
        cancelText="Cancel"
        confirmButtonColor="danger"
        confirmDisabled={!isConfirmed}
        handleConfirm={onConfirm}
        handleCancel={onClose}
      >
        <p className="modal-description">
          Are you sure you want to permanently delete <strong>"{collection.name}"</strong>?
        </p>
        <div className="collection-info-card">
          <div className="collection-name">{collection.name}</div>
          <div className="collection-path">{collection.pathname}</div>
        </div>
        {existsOnDisk ? (
          <p className="warning-text">
            This action cannot be undone. The collection files will be permanently deleted from disk.
          </p>
        ) : (
          <p className="warning-text">
            This folder no longer exists on disk. Only the workspace entry will be removed; nothing is deleted.
          </p>
        )}
        <div className="delete-confirmation">
          <label htmlFor="delete-confirm-input">
            Type <span className="delete-keyword">{existsOnDisk ? 'delete' : 'remove'}</span> to confirm
          </label>
          <input
            id="delete-confirm-input"
            type="text"
            value={confirmText}
            onChange={(e) => setConfirmText(e.target.value)}
            placeholder={existsOnDisk ? 'delete' : 'remove'}
            autoComplete="off"
            autoFocus
          />
        </div>
      </Modal>
    </StyledWrapper>
  );
};

export default DeleteCollection;
