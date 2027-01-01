import React from 'react';
import MenuDropdown from 'ui/MenuDropdown';
import { cursorAnchorStyle } from 'utils/common/cursorAnchor';
import { runTextAction, TEXT_CONTEXT_SHORTCUTS } from 'utils/contextMenu/textActions';

const SetAsVariableMenu = ({ selection, onNewVariable, onClose }) => {
  const hasSelection = !!selection?.text;
  const editable = !!selection?.editable;

  const items = [
    { id: 'undo', label: 'Undo', shortcut: TEXT_CONTEXT_SHORTCUTS.undo, disabled: !editable, onClick: () => runTextAction('undo', selection) },
    { type: 'divider', id: 'divider-undo' },
    { id: 'cut', label: 'Cut', shortcut: TEXT_CONTEXT_SHORTCUTS.cut, disabled: !editable || !hasSelection, onClick: () => runTextAction('cut', selection) },
    { id: 'copy', label: 'Copy', shortcut: TEXT_CONTEXT_SHORTCUTS.copy, disabled: !hasSelection, onClick: () => runTextAction('copy', selection) },
    { id: 'paste', label: 'Paste', shortcut: TEXT_CONTEXT_SHORTCUTS.paste, disabled: !editable, onClick: () => runTextAction('paste', selection) },
    { id: 'delete', label: 'Delete', disabled: !editable || !hasSelection, onClick: () => runTextAction('delete', selection) },
    { id: 'select-all', label: 'Select All', shortcut: TEXT_CONTEXT_SHORTCUTS.selectAll, onClick: () => runTextAction('selectAll', selection) },
    { type: 'divider', id: 'divider-variable' },
    { id: 'new', label: 'Set as variable', disabled: !hasSelection, onClick: onNewVariable }
  ];

  return (
    <MenuDropdown
      items={items}
      placement="bottom-start"
      opened={true}
      onChange={(isOpen) => !isOpen && onClose()}
      appendTo={document.body}
      data-testid="set-as-variable-menu"
    >
      <div style={cursorAnchorStyle(selection)} />
    </MenuDropdown>
  );
};

export default SetAsVariableMenu;
