import { useEffect } from 'react';
import {
  updateCookies,
  updatePreferences,
  setGitVersion,
  setIsOpeningCollection,
  savePreferences
} from 'providers/ReduxStore/slices/app';
import { currentZoomPercentage, nextZoomPercentage, withZoomPercentage } from 'utils/common/zoom';
import {
  updateServerStatus,
  addRequestLogEntries,
  syncRunningMockServers
} from 'providers/ReduxStore/slices/mock-server/index';
import { isMockServerLogListening } from 'utils/mock-server/mock-server-log-subscription';
import { mockServerFileEvent, mockServerFileDeletedEvent } from 'utils/mock-server/mock-server-instances';
import {
  addTab
} from 'providers/ReduxStore/slices/tabs';
import {
  brunoConfigUpdateEvent,
  collectionAddDirectoryEvent,
  collectionAddFileEvent,
  collectionChangeFileEvent,
  collectionRenamedEvent,
  collectionUnlinkDirectoryEvent,
  collectionUnlinkEnvFileEvent,
  collectionUnlinkFileEvent,
  processEnvUpdateEvent,
  workspaceEnvUpdateEvent,
  requestCancelled,
  runFolderEvent,
  runRequestEvent,
  scriptEnvironmentUpdateEvent,
  runtimeVariablesUpdateEvent,
  streamDataReceived,
  setDotEnvVariables
} from 'providers/ReduxStore/slices/collections';
import { collectionAddEnvFileEvent, openCollectionEvent, hydrateCollectionWithUiStateSnapshot, persistActiveEnvironment, collectionVariablesUpdateEvent, toggleAllCollectionsExpanded } from 'providers/ReduxStore/slices/collections/actions';
import {
  workspaceOpenedEvent,
  workspaceConfigUpdatedEvent,
  hydrateSnapshotForOpenedCollection,
  restoreActiveWorkspaceFromSnapshot
} from 'providers/ReduxStore/slices/workspaces/actions';
import { workspaceDotEnvUpdateEvent, setWorkspaceDotEnvVariables } from 'providers/ReduxStore/slices/workspaces';
import toast from 'react-hot-toast';
import { useDispatch, useStore } from 'react-redux';
import { isElectron, isMacOS } from 'utils/common/platform';
import { requestQuit } from './ConfirmAppClose/quitRequest';
import { globalEnvironmentsUpdateEvent, updateGlobalEnvironments, _clearScriptGlobalEnvBaseline } from 'providers/ReduxStore/slices/global-environments';
import { collectionAddOauth2CredentialsByUrl, collectionClearOauth2CredentialsByCredentialsId, updateCollectionLoadingState, collectionLoadedFromTree, expandCollection, updateCollectionMountStatus } from 'providers/ReduxStore/slices/collections/index';
import { migrationProgressEvent } from 'providers/ReduxStore/slices/collection-migration';
import { addLog } from 'providers/ReduxStore/slices/logs';
import { loadNotifications } from 'providers/ReduxStore/slices/notifications';
import { updateSystemResources } from 'providers/ReduxStore/slices/performance';
import { apiSpecAddFileEvent, apiSpecChangeFileEvent } from 'providers/ReduxStore/slices/apiSpec';

const useIpcEvents = () => {
  const dispatch = useDispatch();
  const store = useStore();

  useEffect(() => {
    if (!isElectron()) {
      return () => {};
    }

    const { ipcRenderer } = window;

    const _collectionTreeUpdated = (type, val) => {
      if (window.__IS_DEV__) {
        console.log(type);
        console.log(val);
      }
      if (type === 'addDir') {
        dispatch(
          collectionAddDirectoryEvent({
            dir: val
          })
        );
      }
      if (type === 'addFile') {
        dispatch(
          collectionAddFileEvent({
            file: val
          })
        );
      }
      if (type === 'change') {
        dispatch(
          collectionChangeFileEvent({
            file: val
          })
        );
      }
      if (type === 'unlink') {
        setTimeout(() => {
          dispatch(
            collectionUnlinkFileEvent({
              file: val
            })
          );
        }, 100);
      }
      if (type === 'unlinkDir') {
        dispatch(
          collectionUnlinkDirectoryEvent({
            directory: val
          })
        );
      }
      if (type === 'addEnvironmentFile') {
        dispatch(collectionAddEnvFileEvent(val));
      }
      if (type === 'unlinkEnvironmentFile') {
        dispatch(collectionUnlinkEnvFileEvent(val));
      }
    };

    const _apiSpecTreeUpdated = (type, val) => {
      if (window.__IS_DEV__) {
        console.log('API Spec update:', type);
        console.log(val);
      }
      if (type === 'addFile') {
        dispatch(apiSpecAddFileEvent({ data: val }));
      }
      if (type === 'changeFile') {
        dispatch(apiSpecChangeFileEvent({ data: val }));
      }
    };
    ipcRenderer.invoke('renderer:ready');

    // bruno-rs：监听器在本 effect 内同步注册完毕，下一个宏任务再让后端回推启动事件，
    // 既保证不丢事件，也不需要在后端写固定 sleep。
    setTimeout(() => ipcRenderer.invoke('renderer:app-ready'), 0);

    const removeCollectionTreeUpdateListener = ipcRenderer.on('main:collection-tree-updated', _collectionTreeUpdated);

    const removeApiSpecTreeUpdateListener = ipcRenderer.on('main:apispec-tree-updated', _apiSpecTreeUpdated);

    const removeCollectionMigrationProgressListener = ipcRenderer.on(
      'main:collection-migration-progress',
      (progress) => {
        dispatch(migrationProgressEvent(progress));
      }
    );

    const removeOpenCollectionListener = ipcRenderer.on('main:collection-opened', async (pathname, uid, brunoConfig, options) => {
      try {
        await dispatch(openCollectionEvent(uid, pathname, brunoConfig, options));
      } finally {
        dispatch(hydrateSnapshotForOpenedCollection(pathname));
      }
    });

    const removeOpenWorkspaceListener = ipcRenderer.on('main:workspace-opened', (workspacePath, workspaceUid, workspaceConfig) => {
      dispatch(workspaceOpenedEvent(workspacePath, workspaceUid, workspaceConfig));
    });

    const removeOpenCollectionModalListener = ipcRenderer.on('main:open-collection', () => {
      dispatch(setIsOpeningCollection(true));
    });

    // 菜单视图类命令（原生菜单点击/快捷键、macOS 键盘兜底共用同一套动作）：
    // 缩放要同步偏好（设置页显示同一份值），开发者工具直接走现有通道。
    const runMenuCommand = (command) => {
      if (command === 'toggle-devtools') {
        ipcRenderer.invoke('renderer:toggle-devtools');
        return;
      }
      if (command === 'toggle-all-collections') {
        dispatch(toggleAllCollectionsExpanded());
        return;
      }
      if (!['reset-zoom', 'zoom-in', 'zoom-out'].includes(command)) return;
      const state = store.getState();
      const preferences = state.app?.preferences || {};
      const current = currentZoomPercentage(preferences);
      const next = nextZoomPercentage(current, command);
      // 只改偏好；缩放的实际应用由 AppProvider 的 effect 统一处理
      dispatch(savePreferences(withZoomPercentage(preferences, next)));
    };

    const removeMenuCommandListener = ipcRenderer.on('main:menu-command', (command) => {
      runMenuCommand(command);
    });

    const removeWorkspacesReadyListener = ipcRenderer.on('main:workspaces-ready', () => {
      dispatch(restoreActiveWorkspaceFromSnapshot());
    });

    const removeWorkspaceConfigUpdatedListener = ipcRenderer.on('main:workspace-config-updated', (workspacePath, workspaceUid, workspaceConfig) => {
      dispatch(workspaceConfigUpdatedEvent(workspacePath, workspaceUid, workspaceConfig));
    });

    const removeWorkspaceEnvironmentAddedListener = ipcRenderer.on('main:workspace-environment-added', (workspaceUid, file) => {
      const state = store.getState();
      const activeWorkspaceUid = state.workspaces?.activeWorkspaceUid;
      if (activeWorkspaceUid === workspaceUid) {
        const workspace = state.workspaces?.workspaces?.find((w) => w.uid === workspaceUid);
        if (workspace) {
          ipcRenderer.invoke('renderer:get-global-environments', {
            workspaceUid,
            workspacePath: workspace.pathname
          }).then((result) => {
            dispatch(updateGlobalEnvironments(result));
          }).catch((error) => {
            console.error('Error refreshing global environments:', error);
          });
        }
      }
    });

    const removeWorkspaceEnvironmentChangedListener = ipcRenderer.on('main:workspace-environment-changed', (workspaceUid, file) => {
      const state = store.getState();
      const activeWorkspaceUid = state.workspaces?.activeWorkspaceUid;
      if (activeWorkspaceUid === workspaceUid) {
        const workspace = state.workspaces?.workspaces?.find((w) => w.uid === workspaceUid);
        if (workspace) {
          ipcRenderer.invoke('renderer:get-global-environments', {
            workspaceUid,
            workspacePath: workspace.pathname
          }).then((result) => {
            dispatch(updateGlobalEnvironments(result));
          }).catch((error) => {
            console.error('Error refreshing global environments:', error);
          });
        }
      }
    });

    const removeWorkspaceEnvironmentDeletedListener = ipcRenderer.on('main:workspace-environment-deleted', (workspaceUid, environmentUid) => {
      const state = store.getState();
      const activeWorkspaceUid = state.workspaces?.activeWorkspaceUid;
      if (activeWorkspaceUid === workspaceUid) {
        const workspace = state.workspaces?.workspaces?.find((w) => w.uid === workspaceUid);
        if (workspace) {
          ipcRenderer.invoke('renderer:get-global-environments', {
            workspaceUid,
            workspacePath: workspace.pathname
          }).then((result) => {
            dispatch(updateGlobalEnvironments(result));
          }).catch((error) => {
            console.error('Error refreshing global environments:', error);
          });
        }
      }
    });

    const removeDisplayErrorListener = ipcRenderer.on('main:display-error', (error) => {
      if (typeof error === 'string') {
        return toast.error(error || 'Something went wrong!');
      }
      if (typeof error === 'object') {
        return toast.error(error.message || 'Something went wrong!');
      }
    });

    const removeRuntimeVariablesUpdateListener = ipcRenderer.on('main:runtime-variables-update', (val) => {
      dispatch(runtimeVariablesUpdateEvent(val));
    });

    const removeScriptEnvUpdateListener = ipcRenderer.on('main:script-environment-update', (val) => {
      dispatch(scriptEnvironmentUpdateEvent(val));
      if (val.collectionUid) {
        dispatch(persistActiveEnvironment(val.collectionUid));
      }
    });

    const removeGlobalEnvironmentVariablesUpdateListener = ipcRenderer.on('main:global-environment-variables-update', (val) => {
      dispatch(globalEnvironmentsUpdateEvent(val));
    });

    const removeCollectionVariablesUpdateListener = ipcRenderer.on('main:collection-variables-update', (val) => {
      dispatch(collectionVariablesUpdateEvent(val));
    });

    const removeCollectionRenamedListener = ipcRenderer.on('main:collection-renamed', (val) => {
      dispatch(collectionRenamedEvent(val));
    });

    const removeRunFolderEventListener = ipcRenderer.on('main:run-folder-event', (val) => {
      // Folder runs reuse the workspace baseline across N requests; clear it
      // per request so request N's global-env update doesn't diff against
      // request N-1's pre-flush snapshot.
      if (val.type === 'testrun-started' || val.type === 'request-queued') {
        dispatch(_clearScriptGlobalEnvBaseline());
      }
      dispatch(runFolderEvent(val));
    });

    const removeRunRequestEventListener = ipcRenderer.on('main:run-request-event', (val) => {
      dispatch(runRequestEvent(val));
    });

    const removeProcessEnvUpdatesListener = ipcRenderer.on('main:process-env-update', (val) => {
      dispatch(processEnvUpdateEvent(val));
    });

    const removeWorkspaceDotEnvUpdatesListener = ipcRenderer.on('main:workspace-dotenv-update', (val) => {
      dispatch(workspaceDotEnvUpdateEvent(val));
      dispatch(workspaceEnvUpdateEvent({ processEnvVariables: val.processEnvVariables }));
    });

    const removeDotEnvFileUpdateListener = ipcRenderer.on('main:dotenv-file-update', (val) => {
      const { type, collectionUid, workspaceUid, filename, variables, exists, processEnvVariables } = val;

      if (type === 'collection' && collectionUid) {
        dispatch(setDotEnvVariables({
          collectionUid,
          variables,
          exists,
          filename
        }));
        if (filename === '.env') {
          dispatch(processEnvUpdateEvent({ collectionUid, processEnvVariables }));
        }
      } else if (type === 'workspace' && workspaceUid) {
        dispatch(setWorkspaceDotEnvVariables({
          workspaceUid,
          variables,
          exists,
          filename
        }));
        if (filename === '.env') {
          dispatch(workspaceDotEnvUpdateEvent(val));
          dispatch(workspaceEnvUpdateEvent({ processEnvVariables }));
        }
      }
    });

    const removeConsoleLogListener = ipcRenderer.on('main:console-log', (val) => {
      console[val.type](...val.args);
      dispatch(addLog({
        type: val.type,
        args: val.args,
        timestamp: new Date().toISOString()
      }));
    });

    const removeSystemResourcesListener = ipcRenderer.on('main:filesync-system-resources', (resourceData) => {
      dispatch(updateSystemResources(resourceData));
    });

    const removeConfigUpdatesListener = ipcRenderer.on('main:bruno-config-update', (val) =>
      dispatch(brunoConfigUpdateEvent(val))
    );

    const openPreferencesTab = () => {
      const state = store.getState();
      const activeWorkspaceUid = state.workspaces?.activeWorkspaceUid;
      const workspaces = state.workspaces?.workspaces;
      const tabs = state.tabs?.tabs;
      const activeTabUid = state.tabs?.activeTabUid;
      const activeTab = tabs?.find((t) => t.uid === activeTabUid);

      const activeWorkspace = workspaces?.find((w) => w.uid === activeWorkspaceUid);
      const collectionUid = activeTab?.collectionUid || activeWorkspace?.scratchCollectionUid;

      dispatch(
        addTab({
          type: 'preferences',
          uid: collectionUid ? `${collectionUid}-preferences` : 'preferences',
          collectionUid
        })
      );
    };

    const removeShowPreferencesListener = ipcRenderer.on('main:open-preferences', () => {
      openPreferencesTab();
    });

    // macOS 菜单快捷键兜底：原生菜单的 key equivalent 正常由 AppKit 在事件到达
    // webview 之前拦截，这里不会触发；一旦菜单栏没生效（应用未激活、菜单没挂上等），
    // 按键会落到页面里，由这里执行和点菜单完全相同的动作。非 macOS 不挂（Windows/Linux
    // 是前端自绘菜单，快捷键走各自组件）。
    const handleMacMenuShortcut = (event) => {
      if (!isMacOS() || event.isComposing) return;
      const { code, altKey, shiftKey, metaKey, ctrlKey } = event;
      let action = null;

      if (metaKey && ctrlKey && !altKey && !shiftKey && code === 'KeyF') {
        // 系统全屏快捷键 Ctrl+Cmd+F
        action = () => ipcRenderer.invoke('renderer:toggle-fullscreen');
      } else if (metaKey && !ctrlKey) {
        if (altKey) {
          if (!shiftKey && code === 'KeyI') action = () => runMenuCommand('toggle-devtools');
        } else if (code === 'KeyQ' && !shiftKey) {
          action = requestQuit;
        } else if (code === 'KeyO' && !shiftKey) {
          action = () => dispatch(setIsOpeningCollection(true));
        } else if (code === 'Comma' && !shiftKey) {
          action = openPreferencesTab;
        } else if (code === 'Digit0' && !shiftKey) {
          action = () => runMenuCommand('reset-zoom');
        } else if (code === 'Equal') {
          // 同时接受 Cmd+= 与 Cmd+Shift+=（即 Cmd++）
          action = () => runMenuCommand('zoom-in');
        } else if (code === 'Minus' && !shiftKey) {
          action = () => runMenuCommand('zoom-out');
        }
      }

      if (!action) return;
      event.preventDefault();
      event.stopPropagation();
      // 长按重复触发只吞掉默认行为，不重复执行动作
      if (!event.repeat) action();
    };
    window.addEventListener('keydown', handleMacMenuShortcut, true);

    const removePreferencesUpdatesListener = ipcRenderer.on('main:load-preferences', (val) => {
      dispatch(updatePreferences(val));
    });

    const removeCookieUpdateListener = ipcRenderer.on('main:cookies-update', (val) => {
      dispatch(updateCookies(val));
    });

    const removeGlobalEnvironmentsUpdatesListener = ipcRenderer.on('main:load-global-environments', (val) => {
      dispatch(updateGlobalEnvironments(val));
    });

    const removeSnapshotHydrationListener = ipcRenderer.on('main:hydrate-app-with-ui-state-snapshot', (val) => {
      dispatch(hydrateCollectionWithUiStateSnapshot(val));
    });

    const removeCollectionOauth2CredentialsUpdatesListener = ipcRenderer.on('main:credentials-update', (val) => {
      const payload = {
        ...val,
        itemUid: val.itemUid || null,
        folderUid: val.folderUid || null,
        credentialsId: val.credentialsId || 'credentials'
      };
      dispatch(collectionAddOauth2CredentialsByUrl(payload));
    });

    const removeCollectionOauth2CredentialsClearListener = ipcRenderer.on('main:credentials-clear', (val) => {
      dispatch(collectionClearOauth2CredentialsByCredentialsId(val));
    });

    const removeHttpStreamNewDataListener = ipcRenderer.on('main:http-stream-new-data', (val) => {
      dispatch(streamDataReceived(val));
    });

    const removeHttpStreamEndListener = ipcRenderer.on('main:http-stream-end', (val) => {
      dispatch(requestCancelled(val));
    });

    const removeCollectionLoadingStateListener = ipcRenderer.on('main:collection-loading-state-updated', (val) => {
      dispatch(updateCollectionLoadingState(val));
    });

    const gitVersionListener = ipcRenderer.on('main:git-version', (val) => {
      dispatch(setGitVersion(val));
    });

    // Mock server events
    const removeMockServerStatusListener = ipcRenderer.on('main:mock-server-status-changed', (val) => {
      dispatch(updateServerStatus(val));
    });

    const removeMockServerRequestLogListener = ipcRenderer.on('main:mock-server-request-log-batch', (val) => {
      if (!isMockServerLogListening(val?.mockServerUid)) {
        return;
      }

      dispatch(addRequestLogEntries(val));
    });

    const removeMockServerAddedListener = ipcRenderer.on('main:workspace-mock-server-added', (workspaceUid, mockServerFile) => {
      dispatch(mockServerFileEvent(workspaceUid, mockServerFile));
    });

    const removeMockServerChangedListener = ipcRenderer.on('main:workspace-mock-server-changed', (workspaceUid, mockServerFile) => {
      dispatch(mockServerFileEvent(workspaceUid, mockServerFile));
    });

    const removeMockServerDeletedListener = ipcRenderer.on('main:workspace-mock-server-deleted', (workspaceUid, mockServerUid) => {
      dispatch(mockServerFileDeletedEvent(workspaceUid, mockServerUid));
    });

    const removeLoadNotificationsListener = ipcRenderer.on('main:load-notifications', (notifications) => {
      dispatch(loadNotifications(notifications));
    });
    dispatch(syncRunningMockServers());

    const removeCollectionTreeLoadedListener = ipcRenderer.on('main:collection-tree-loaded', ({ collectionUid, tree, autoExpand }) => {
      // 事件可能早于 openCollectionEvent 把集合写入 Redux，按 uid 轮询等到集合就位
      let attempts = 0;
      const apply = () => {
        const exists = store.getState().collections.collections.some((c) => c.uid === collectionUid);
        if (!exists && attempts < 100) {
          attempts += 1;
          setTimeout(apply, 50);
          return;
        }
        dispatch(collectionLoadedFromTree({ collectionUid, tree }));
        // bruno-rs：树加载即视为已挂载；是否展开由事件携带的 autoExpand 决定：
        // 启动/切换工作区时为 false（集合默认折叠），用户主动新建/导入/打开时为 true。
        dispatch(updateCollectionMountStatus({ collectionUid, mountStatus: 'mounted' }));
        if (autoExpand) {
          dispatch(expandCollection(collectionUid));
        }
      };
      apply();
    });

    const removeCollectionLoadingStateV2Listener = ipcRenderer.on('main:collection-loading-state-updated-v2', (val) => {
      dispatch(updateCollectionLoadingState(val));
    });

    const removeBrunoConfigUpdateV2Listener = ipcRenderer.on('main:bruno-config-update-v2', (val) => {
      dispatch(brunoConfigUpdateEvent(val));
    });

    return () => {
      window.removeEventListener('keydown', handleMacMenuShortcut, true);
      removeCollectionTreeLoadedListener();
      removeCollectionLoadingStateV2Listener();
      removeBrunoConfigUpdateV2Listener();
      removeCollectionTreeUpdateListener();
      removeApiSpecTreeUpdateListener();
      removeOpenCollectionListener();
      removeCollectionMigrationProgressListener();
      removeOpenWorkspaceListener();
      removeOpenCollectionModalListener();
      removeMenuCommandListener();
      removeWorkspacesReadyListener();
      removeWorkspaceConfigUpdatedListener();
      removeWorkspaceEnvironmentAddedListener();
      removeWorkspaceEnvironmentChangedListener();
      removeWorkspaceEnvironmentDeletedListener();
      removeDisplayErrorListener();
      removeScriptEnvUpdateListener();
      removeGlobalEnvironmentVariablesUpdateListener();
      removeCollectionRenamedListener();
      removeRunFolderEventListener();
      removeRunRequestEventListener();
      removeProcessEnvUpdatesListener();
      removeWorkspaceDotEnvUpdatesListener();
      removeDotEnvFileUpdateListener();
      removeConsoleLogListener();
      removeConfigUpdatesListener();
      removeShowPreferencesListener();
      removePreferencesUpdatesListener();
      removeCookieUpdateListener();
      removeGlobalEnvironmentsUpdatesListener();
      removeSnapshotHydrationListener();
      removeCollectionOauth2CredentialsUpdatesListener();
      removeCollectionOauth2CredentialsClearListener();
      removeHttpStreamNewDataListener();
      removeHttpStreamEndListener();
      removeCollectionLoadingStateListener();
      removeCollectionVariablesUpdateListener();
      removeRuntimeVariablesUpdateListener();
      removeSystemResourcesListener();
      gitVersionListener();
      removeMockServerStatusListener();
      removeMockServerRequestLogListener();
      removeMockServerAddedListener();
      removeMockServerChangedListener();
      removeMockServerDeletedListener();
      removeLoadNotificationsListener();
    };
  }, [isElectron]);
};

export default useIpcEvents;
