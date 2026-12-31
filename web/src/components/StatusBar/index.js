import React, { useState } from 'react';
import { useSelector, useDispatch } from 'react-redux';
import { selectActiveTab } from 'src/selectors/tab';
import {
  IconSettings,
  IconCookie,
  IconSearch,
  IconPalette,
  IconTerminal2,
  IconNetwork,
  IconDashboard,
  IconTerminal
} from '@tabler/icons';
import Mousetrap from 'mousetrap';
import { getKeyBindingsForActionAllOS } from 'providers/Hotkeys/keyMappings';
import ToolHint from 'components/ToolHint';
import Cookies from 'components/Cookies';
import Notifications from 'components/Notifications';
import Portal from 'components/Portal';
import ThemeDropdown from './ThemeDropdown';
import { openConsoleTab, closeConsole } from 'providers/ReduxStore/slices/logs';
import { addTab } from 'providers/ReduxStore/slices/tabs';
import { useApp } from 'providers/App';
import StyledWrapper from './StyledWrapper';

// 底部工具面板入口：直接平铺四个标签，替代原来的「Dev Tools」聚合入口
const DEVTOOLS_ENTRIES = [
  { key: 'console', label: 'Console', icon: IconTerminal2 },
  { key: 'network', label: 'Network', icon: IconNetwork },
  { key: 'performance', label: 'Performance', icon: IconDashboard },
  { key: 'terminal', label: 'Terminal', icon: IconTerminal }
];

const StatusBar = () => {
  const dispatch = useDispatch();
  const activeWorkspaceUid = useSelector((state) => state.workspaces.activeWorkspaceUid);
  const workspaces = useSelector((state) => state.workspaces.workspaces);
  const activeTab = useSelector(selectActiveTab);
  const logs = useSelector((state) => state.logs.logs);
  const isConsoleOpen = useSelector((state) => state.logs.isConsoleOpen);
  const activeDevtoolsTab = useSelector((state) => state.logs.activeTab);
  const [cookiesOpen, setCookiesOpen] = useState(false);
  const { version } = useApp();

  const activeWorkspace = workspaces.find((w) => w.uid === activeWorkspaceUid);

  const errorCount = logs.filter((log) => log.type === 'error').length;

  // 点击入口：未打开则展开并切到该标签；已打开且当前就在该标签时再次点击收起
  const handleDevtoolsEntryClick = (tab) => {
    if (isConsoleOpen && activeDevtoolsTab === tab) {
      dispatch(closeConsole());
      return;
    }
    dispatch(openConsoleTab(tab));
  };

  const handlePreferencesClick = () => {
    const collectionUid = activeTab?.collectionUid || activeWorkspace?.scratchCollectionUid;

    dispatch(
      addTab({
        type: 'preferences',
        uid: collectionUid ? `${collectionUid}-preferences` : 'preferences',
        collectionUid: collectionUid
      })
    );
  };

  const openGlobalSearch = () => {
    const bindings = getKeyBindingsForActionAllOS('globalSearch') || [];
    bindings.forEach((binding) => {
      Mousetrap.trigger(binding);
    });
  };

  return (
    <StyledWrapper>
      {cookiesOpen && (
        <Portal>
          <Cookies
            onClose={() => {
              setCookiesOpen(false);
              document.querySelector('[data-trigger="cookies"]').focus();
            }}
            aria-modal="true"
            role="dialog"
            aria-labelledby="cookies-title"
            aria-describedby="cookies-description"
          />
        </Portal>
      )}

      <div className="status-bar">
        <div className="status-bar-section">
          <div className="flex items-center gap-3">
            <button
              className="status-bar-button"
              data-trigger="search"
              onClick={openGlobalSearch}
              tabIndex={0}
              aria-label="Global Search"
            >
              <div className="console-button-content">
                <IconSearch size={16} strokeWidth={1.5} aria-hidden="true" />
                <span className="console-label">Search</span>
              </div>
            </button>

            <button
              className="status-bar-button"
              data-trigger="cookies"
              onClick={() => setCookiesOpen(true)}
              tabIndex={0}
              aria-label="Open Cookies"
            >
              <div className="console-button-content">
                <IconCookie size={16} strokeWidth={1.5} aria-hidden="true" />
                <span className="console-label">Cookies</span>
              </div>
            </button>

            <div className="status-bar-divider"></div>

            <div className="status-bar-devtools-group">
              {DEVTOOLS_ENTRIES.map(({ key, label, icon: Icon }) => {
                const isActive = isConsoleOpen && activeDevtoolsTab === key;
                return (
                  <button
                    key={key}
                    className={`status-bar-button devtools-entry ${isActive ? 'active' : ''} ${
                      key === 'console' && errorCount > 0 ? 'has-errors' : ''
                    }`}
                    data-trigger={`devtools-${key}`}
                    data-testid={`devtools-entry-${key}`}
                    onClick={() => handleDevtoolsEntryClick(key)}
                    tabIndex={0}
                    aria-label={
                      key === 'console' && errorCount > 0
                        ? `Open ${label} (${errorCount} errors)`
                        : `Open ${label}`
                    }
                    aria-pressed={isActive}
                  >
                    <div className="console-button-content">
                      <Icon size={16} strokeWidth={1.5} aria-hidden="true" />
                      <span className="console-label">{label}</span>
                      {key === 'console' && errorCount > 0 && (
                        <span className="error-count-inline">{errorCount}</span>
                      )}
                    </div>
                  </button>
                );
              })}
            </div>
          </div>
        </div>

        <div className="status-bar-section">
          <div className="flex items-center gap-3">
            <div className="status-bar-group">
              <ToolHint text="Preferences" toolhintId="Preferences" place="top-start" offset={10}>
                <button
                  className="status-bar-button preferences-button"
                  data-trigger="preferences"
                  onClick={handlePreferencesClick}
                  tabIndex={0}
                  aria-label="Open Preferences"
                >
                  <IconSettings size={16} strokeWidth={1.5} aria-hidden="true" />
                </button>
              </ToolHint>

              <ThemeDropdown>
                <button
                  className="status-bar-button"
                  data-trigger="theme"
                  tabIndex={0}
                  aria-label="Change Theme"
                >
                  <IconPalette size={16} strokeWidth={1.5} aria-hidden="true" />
                </button>
              </ThemeDropdown>

              <ToolHint text="Notifications" toolhintId="Notifications" place="top" offset={10}>
                <div className="status-bar-button">
                  <Notifications />
                </div>
              </ToolHint>
            </div>

            <div className="status-bar-divider"></div>

            <div className="status-bar-version">
              v{version}
            </div>
          </div>
        </div>
      </div>
    </StyledWrapper>
  );
};

export default StatusBar;
