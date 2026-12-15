import React, { useCallback, useEffect, useMemo, useState } from 'react';
import classNames from 'classnames';
import styled from 'styled-components';
import { useDispatch, useSelector } from 'react-redux';
import MenuDropdown from 'ui/MenuDropdown';
import Modal from 'components/Modal';
import Portal from 'components/Portal';
import { useApp } from 'providers/App';
import { savePreferences } from 'providers/ReduxStore/slices/app';
import { toggleAllCollectionsExpanded } from 'providers/ReduxStore/slices/collections/actions';
import { getWorkspaceCollections } from 'utils/collections';
import { currentZoomPercentage, nextZoomPercentage, withZoomPercentage } from 'utils/common/zoom';
import StyledWrapper from './StyledWrapper';

const REPOSITORY_URL = 'https://github.com/mailbyms/bruno-rs';

const AboutBody = styled.div`
  line-height: 1.9;
  color: ${(props) => props.theme.text};

  a {
    color: #4f6ad9;
    cursor: pointer;
    word-break: break-all;
  }
`;

const shortcut = (text) => <span className="shortcut">{text}</span>;

/**
 * 顶部菜单栏：文件 / 编辑 / 视图 / 帮助 常驻显示，点一项展开对应下拉。
 * 同一时间只允许一个菜单展开；某个菜单已展开时，鼠标划过其它项直接切换。
 */
const AppMenu = () => {
  const [openId, setOpenId] = useState(null);
  const [aboutOpen, setAboutOpen] = useState(false);
  const { ipcRenderer } = window;
  // 版本号跟 web/package.json 走，避免发版时漏改
  const { version } = useApp();
  const dispatch = useDispatch();
  const preferences = useSelector((state) => state.app.preferences);
  const allCollectionsCollapsed = useSelector((state) => {
    const { collections } = state.collections;
    const { workspaces, activeWorkspaceUid } = state.workspaces;
    const activeWorkspace = workspaces.find((w) => w.uid === activeWorkspaceUid);
    const workspaceCollections = getWorkspaceCollections({ collections, workspaces, activeWorkspace });
    return workspaceCollections.length > 0 && workspaceCollections.every((collection) => collection.collapsed);
  });

  // 缩放以 preferences.display.zoomPercentage 为准，实际应用由 AppProvider 统一处理
  const handleZoom = useCallback(
    (action) => {
      const current = currentZoomPercentage(preferences);
      const next = nextZoomPercentage(current, action);
      dispatch(savePreferences(withZoomPercentage(preferences, next)));
    },
    [preferences, dispatch]
  );

  const menus = useMemo(
    () => [
      {
        id: 'file',
        label: '文件',
        items: [
          {
            id: 'open-collection',
            label: '打开集合',
            onClick: () => ipcRenderer?.send('renderer:open-collection')
          },
          { type: 'divider', id: 'file-div-1' },
          {
            id: 'preferences',
            label: '偏好设置',
            rightSection: shortcut('Ctrl+,'),
            onClick: () => ipcRenderer?.invoke('renderer:open-preferences')
          },
          { type: 'divider', id: 'file-div-2' },
          {
            id: 'quit',
            label: '退出',
            rightSection: shortcut('Alt+F4'),
            onClick: () => ipcRenderer?.send('renderer:window-close')
          }
        ]
      },
      {
        id: 'edit',
        label: '编辑',
        items: [
          { id: 'undo', label: '撤销', rightSection: shortcut('Ctrl+Z'), onClick: () => document.execCommand('undo') },
          { id: 'redo', label: '重做', rightSection: shortcut('Ctrl+Y'), onClick: () => document.execCommand('redo') },
          { type: 'divider', id: 'edit-div-1' },
          { id: 'cut', label: '剪切', rightSection: shortcut('Ctrl+X'), onClick: () => document.execCommand('cut') },
          { id: 'copy', label: '复制', rightSection: shortcut('Ctrl+C'), onClick: () => document.execCommand('copy') },
          { id: 'paste', label: '粘贴', rightSection: shortcut('Ctrl+V'), onClick: () => document.execCommand('paste') },
          { type: 'divider', id: 'edit-div-2' },
          { id: 'select-all', label: '全选', rightSection: shortcut('Ctrl+A'), onClick: () => document.execCommand('selectAll') }
        ]
      },
      {
        id: 'view',
        label: '视图',
        items: [
          {
            id: 'toggle-all-collections',
            label: allCollectionsCollapsed ? '全部展开' : '全部折叠',
            onClick: () => dispatch(toggleAllCollectionsExpanded())
          },
          { type: 'divider', id: 'view-div-collections' },
          {
            id: 'toggle-devtools',
            label: '开发者工具',
            rightSection: shortcut('Ctrl+Shift+I'),
            onClick: () => ipcRenderer?.invoke('renderer:toggle-devtools')
          },
          { type: 'divider', id: 'view-div-1' },
          {
            id: 'reset-zoom',
            label: '重置缩放',
            rightSection: shortcut('Ctrl+0'),
            onClick: () => handleZoom('reset-zoom')
          },
          {
            id: 'zoom-in',
            label: '放大',
            rightSection: shortcut('Ctrl++'),
            onClick: () => handleZoom('zoom-in')
          },
          {
            id: 'zoom-out',
            label: '缩小',
            rightSection: shortcut('Ctrl+-'),
            onClick: () => handleZoom('zoom-out')
          },
          { type: 'divider', id: 'view-div-2' },
          {
            id: 'toggle-fullscreen',
            label: '全屏',
            rightSection: shortcut('F11'),
            onClick: () => ipcRenderer?.invoke('renderer:toggle-fullscreen')
          }
        ]
      },
      {
        id: 'help',
        label: '帮助',
        items: [{ id: 'about', label: '关于 Bruno RS', onClick: () => setAboutOpen(true) }]
      }
    ],
    [ipcRenderer, handleZoom, allCollectionsCollapsed, dispatch]
  );

  // 菜单展开时用 ←/→ 在菜单栏里横向切换（↑/↓/Enter/Esc 由 MenuDropdown 自己处理）
  useEffect(() => {
    if (!openId) return;
    const onKeyDown = (event) => {
      if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') return;
      event.preventDefault();
      const index = menus.findIndex((menu) => menu.id === openId);
      if (index === -1) return;
      const step = event.key === 'ArrowRight' ? 1 : menus.length - 1;
      setOpenId(menus[(index + step) % menus.length].id);
    };
    document.addEventListener('keydown', onKeyDown);
    return () => document.removeEventListener('keydown', onKeyDown);
  }, [openId, menus]);

  return (
    <>
      <StyledWrapper className="app-menu">
        {menus.map((menu) => (
          <MenuDropdown
            key={menu.id}
            items={menu.items}
            placement="bottom-start"
            showTickMark={false}
            opened={openId === menu.id}
            onChange={(open) => setOpenId(open ? menu.id : null)}
          >
            <button
              type="button"
              className={classNames('menubar-item', { 'is-open': openId === menu.id })}
              data-testid={`menubar-${menu.id}`}
              onMouseEnter={() => {
                if (openId && openId !== menu.id) setOpenId(menu.id);
              }}
            >
              {menu.label}
            </button>
          </MenuDropdown>
        ))}
      </StyledWrapper>

      {aboutOpen && (
        // 弹窗挂到 body：菜单栏所在的标题栏容器是拖动区且只有 36px 高，
        // 弹窗留在里面时点 X / 遮罩都关不掉（实测），挂到 body 后正常
        <Portal>
          <Modal
            title="关于 Bruno RS"
            handleCancel={() => setAboutOpen(false)}
            hideFooter
            dataTestId="about-modal"
          >
            <AboutBody>
              <div>版本：{version}</div>
              <div>
                Git 仓库：
                <a
                  href={REPOSITORY_URL}
                  onClick={(e) => {
                    e.preventDefault();
                    window.ipcRenderer?.openExternal(REPOSITORY_URL);
                  }}
                >
                  {REPOSITORY_URL}
                </a>
              </div>
            </AboutBody>
          </Modal>
        </Portal>
      )}
    </>
  );
};

export default AppMenu;
