import styled from 'styled-components';

const StyledWrapper = styled.div`
  display: flex;
  align-items: center;
  gap: 2px;
  height: 100%;
  -webkit-app-region: no-drag;

  /* 常驻文字菜单：文件 / 编辑 / 视图 / 帮助 */
  .menubar-item {
    height: 26px;
    padding: 0 10px;
    border: 0;
    border-radius: 6px;
    background: transparent;
    color: ${(props) => props.theme.text};
    font-family: inherit;
    font-size: 12.5px;
    line-height: 1;
    white-space: nowrap;
    cursor: default;
    user-select: none;
    transition: background-color 0.12s ease;

    &:hover,
    &.is-open {
      background: ${(props) => props.theme.sidebar.collection.item.hoverBg};
    }

    &:focus-visible {
      outline: 1px solid ${(props) => props.theme.text};
      outline-offset: -2px;
    }
  }

  .shortcut {
    font-size: 11px;
    color: ${(props) => props.theme.dropdown.mutedText};
  }
`;

export default StyledWrapper;
