import React, { useState } from 'react';
import { IconMenu2 } from '@tabler/icons';
import styled from 'styled-components';
import MenuDropdown from 'ui/MenuDropdown';
import ActionIcon from 'ui/ActionIcon';
import Modal from 'components/Modal';
import StyledWrapper from './StyledWrapper';

const APP_VERSION = '0.2.0';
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

const AppMenu = () => {
  const [isOpen, setIsOpen] = useState(false);
  const [aboutOpen, setAboutOpen] = useState(false);
  const { ipcRenderer } = window;

  const menuItems = [
    {
      id: 'file',
      label: '文件',
      submenu: [
        {
          id: 'open-collection',
          label: '打开集合',
          onClick: () => ipcRenderer?.send('renderer:open-collection')
        },
        { type: 'divider', id: 'file-div-1' },
        {
          id: 'preferences',
          label: '偏好设置',
          rightSection: <span className="shortcut">Ctrl+,</span>,
          onClick: () => ipcRenderer?.invoke('renderer:open-preferences')
        },
        { type: 'divider', id: 'file-div-2' },
        {
          id: 'quit',
          label: '退出',
          rightSection: <span className="shortcut">Alt+F4</span>,
          onClick: () => ipcRenderer?.send('renderer:window-close')
        }
      ]
    },
    {
      id: 'edit',
      label: '编辑',
      submenu: [
        {
          id: 'undo',
          label: '撤销',
          rightSection: <span className="shortcut">Ctrl+Z</span>,
          onClick: () => document.execCommand('undo')
        },
        {
          id: 'redo',
          label: '重做',
          rightSection: <span className="shortcut">Ctrl+Y</span>,
          onClick: () => document.execCommand('redo')
        },
        { type: 'divider', id: 'edit-div-1' },
        {
          id: 'cut',
          label: '剪切',
          rightSection: <span className="shortcut">Ctrl+X</span>,
          onClick: () => document.execCommand('cut')
        },
        {
          id: 'copy',
          label: '复制',
          rightSection: <span className="shortcut">Ctrl+C</span>,
          onClick: () => document.execCommand('copy')
        },
        {
          id: 'paste',
          label: '粘贴',
          rightSection: <span className="shortcut">Ctrl+V</span>,
          onClick: () => document.execCommand('paste')
        },
        { type: 'divider', id: 'edit-div-2' },
        {
          id: 'select-all',
          label: '全选',
          rightSection: <span className="shortcut">Ctrl+A</span>,
          onClick: () => document.execCommand('selectAll')
        }
      ]
    },
    {
      id: 'view',
      label: '视图',
      submenu: [
        {
          id: 'toggle-devtools',
          label: '开发者工具',
          rightSection: <span className="shortcut">Ctrl+Shift+I</span>,
          onClick: () => ipcRenderer?.invoke('renderer:toggle-devtools')
        },
        { type: 'divider', id: 'view-div-1' },
        {
          id: 'reset-zoom',
          label: '重置缩放',
          rightSection: <span className="shortcut">Ctrl+0</span>,
          onClick: () => ipcRenderer?.invoke('renderer:reset-zoom')
        },
        {
          id: 'zoom-in',
          label: '放大',
          rightSection: <span className="shortcut">Ctrl++</span>,
          onClick: () => ipcRenderer?.invoke('renderer:zoom-in')
        },
        {
          id: 'zoom-out',
          label: '缩小',
          rightSection: <span className="shortcut">Ctrl+-</span>,
          onClick: () => ipcRenderer?.invoke('renderer:zoom-out')
        },
        { type: 'divider', id: 'view-div-2' },
        {
          id: 'toggle-fullscreen',
          label: '全屏',
          rightSection: <span className="shortcut">F11</span>,
          onClick: () => ipcRenderer?.invoke('renderer:toggle-fullscreen')
        }
      ]
    },
    {
      id: 'help',
      label: '帮助',
      submenu: [
        {
          id: 'about',
          label: '关于 Bruno RS',
          onClick: () => setAboutOpen(true)
        }
      ]
    }
  ];

  return (
    <>
      <StyledWrapper>
        <MenuDropdown
          opened={isOpen}
          onChange={setIsOpen}
          placement="bottom-start"
          showTickMark={false}
          items={menuItems}
        >
          <ActionIcon label="菜单" size="lg">
            <IconMenu2 size={16} stroke={1.5} />
          </ActionIcon>
        </MenuDropdown>
      </StyledWrapper>

      {aboutOpen && (
        <Modal
          title="关于 Bruno RS"
          handleCancel={() => setAboutOpen(false)}
          hideFooter
          dataTestId="about-modal"
        >
          <AboutBody>
            <div>版本：{APP_VERSION}</div>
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
      )}
    </>
  );
};

export default AppMenu;
