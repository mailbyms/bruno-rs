import styled from 'styled-components';

const Wrapper = styled.div`
  display: flex;
  flex-direction: column;
  flex: 1 1 0%;
  min-height: 0;
  overflow: hidden;
  padding-top: 4px;
  padding-bottom: 4px;

  .collections-list {
    flex: 1 1 0%;
    min-height: 0;
    padding-top: 4px;
    padding-bottom: 4px;
    overflow-y: auto;
    overflow-x: hidden;

    [data-sidebar-row]:focus {
      outline: 1px solid ${(props) => props.theme.sidebar.collection.item.focusBorder};
      outline-offset: -1px;
    }

    [data-sidebar-row]:focus:focus-visible {
      outline: 1px solid ${(props) => props.theme.sidebar.collection.item.focusBorder};
    }
  }
`;

export default Wrapper;
