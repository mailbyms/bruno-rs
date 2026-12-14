import React, { useRef } from 'react';
import { useDispatch, useSelector } from 'react-redux';
import toast from 'react-hot-toast';
import { IconAlertTriangle, IconDots, IconFolder, IconTrash } from '@tabler/icons';
import ActionIcon from 'ui/ActionIcon';
import MenuDropdown from 'ui/MenuDropdown';
import { useSidebarAccordion } from 'components/Sidebar/SidebarAccordionContext';
import { removeCollectionFromWorkspaceAction } from 'providers/ReduxStore/slices/workspaces/actions';
import { showInFolder } from 'providers/ReduxStore/slices/collections/actions';
import StyledWrapper from './StyledWrapper';

/**
 * 工作区里登记了、但磁盘上打不开的集合（目录改名 / 换盘 / 被删）。
 *
 * 以前 buildSidebarEntries 会直接把这些条目丢掉，用户既看不到也没法清理，
 * 只能看到「侧栏空了」而不知道哪条记录在拖着。这里把它们显示成灰色行，
 * 右键菜单提供「在文件夹中显示」（目录还在时）和「移除记录」（不删任何文件）。
 */
const MissingCollectionRow = ({ entry }) => {
  const dispatch = useDispatch();
  const activeWorkspaceUid = useSelector((state) => state.workspaces.activeWorkspaceUid);
  const { dropdownContainerRef } = useSidebarAccordion();
  const menuDropdownRef = useRef(null);

  const pathname = entry?.path;
  const name = entry?.name || pathname;

  const handleRemove = () => {
    dispatch(removeCollectionFromWorkspaceAction(activeWorkspaceUid, pathname))
      .then(() => toast.success(`Removed "${name}" from the workspace`))
      .catch((error) => toast.error(error?.message || 'Failed to remove the collection from the workspace'));
  };

  const handleShowInFolder = () => {
    dispatch(showInFolder(pathname)).catch(() => toast.error('Error opening the folder'));
  };

  const handleRightClick = (event) => {
    event.preventDefault();
    menuDropdownRef.current?.show();
  };

  const menuItems = [
    {
      id: 'show-in-folder',
      leftSection: IconFolder,
      label: 'Show in folder',
      onClick: handleShowInFolder
    },
    {
      id: 'remove-from-workspace',
      leftSection: IconTrash,
      label: 'Remove from workspace',
      onClick: handleRemove
    }
  ];

  return (
    <StyledWrapper>
      <div
        className="missing-collection-row"
        onClick={handleShowInFolder}
        onContextMenu={handleRightClick}
        title={`${name} — ${pathname} (folder is missing)`}
        data-testid="sidebar-missing-collection-row"
        data-missing-collection-path={pathname}
      >
        <div className="flex flex-grow items-center overflow-hidden">
          <span className="missing-badge ml-1" aria-hidden="true">
            <IconAlertTriangle size={14} strokeWidth={2} />
          </span>
          <div className="missing-collection-name w-full">{name}</div>
        </div>
        <div>
          <div className="pr-2" onClick={(e) => e.stopPropagation()}>
            <MenuDropdown
              ref={menuDropdownRef}
              items={menuItems}
              placement="bottom-start"
              appendTo={dropdownContainerRef?.current || document.body}
              popperOptions={{ strategy: 'fixed' }}
            >
              <ActionIcon className="collection-actions">
                <IconDots size={18} />
              </ActionIcon>
            </MenuDropdown>
          </div>
        </div>
      </div>
    </StyledWrapper>
  );
};

export default MissingCollectionRow;
