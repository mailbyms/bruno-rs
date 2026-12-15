import { useCallback, useRef } from 'react';
import { useDispatch } from 'react-redux';
import {
  expandCollection,
  collapseCollection,
  expandItem,
  collapseItem
} from 'providers/ReduxStore/slices/collections';
import { mountCollection } from 'providers/ReduxStore/slices/collections/actions';
import { isCollectionItemCollapsed } from 'utils/collections';

const NAV_KEYS = ['ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight'];

/**
 * 集合树的键盘导航（类似 Windows 资源管理器左侧目录树）：
 * - ↑/↓：在同级与跨级的所有可见行之间移动焦点
 * - →：折叠节点先展开；已展开则进入第一个子项
 * - ←：已展开节点先折叠；否则回到父节点
 * 行由 Virtualized 列表按需渲染，目标行尚未挂载时先 scrollToIndex 再重试聚焦。
 */
const useSidebarTreeKeyboardNavigation = ({ rows, itemsByUid, collectionsByUid, virtuosoRef }) => {
  const dispatch = useDispatch();
  const rowsRef = useRef(rows);
  const itemsByUidRef = useRef(itemsByUid);
  const collectionsByUidRef = useRef(collectionsByUid);
  rowsRef.current = rows;
  itemsByUidRef.current = itemsByUid;
  collectionsByUidRef.current = collectionsByUid;

  const focusRow = useCallback(
    (index) => {
      const targetRows = rowsRef.current || [];
      if (index < 0 || index >= targetRows.length) return;

      const rowEl = () => document.querySelector(`[data-sidebar-row-index="${index}"]`);
      const tryFocus = () => {
        const el = rowEl();
        if (!el) return false;
        el.focus?.();
        return true;
      };

      if (tryFocus()) return;

      virtuosoRef.current?.scrollToIndex?.({ index, align: 'nearest', behavior: 'auto' });
      let attempts = 0;
      const tick = () => {
        if (tryFocus()) return;
        attempts += 1;
        if (attempts < 15) requestAnimationFrame(tick);
      };
      requestAnimationFrame(tick);
    },
    [virtuosoRef]
  );

  return useCallback(
    (event) => {
      if (event.defaultPrevented) return;
      const { key } = event;
      if (!NAV_KEYS.includes(key)) return;
      if (event.altKey || event.ctrlKey || event.metaKey) return;

      const target = event.target;
      if (
        target?.closest?.('input, textarea, select, [contenteditable="true"], [data-no-tree-nav]')
      ) {
        return;
      }

      const currentRows = rowsRef.current || [];
      if (!currentRows.length) return;

      const currentRowEl =
        target?.closest?.('[data-sidebar-row]') || document.activeElement?.closest?.('[data-sidebar-row]');
      const currentIndex = currentRowEl ? Number(currentRowEl.getAttribute('data-sidebar-row-index')) : -1;

      event.preventDefault();
      event.stopPropagation();

      if (key === 'ArrowDown') {
        focusRow(currentIndex < 0 ? 0 : Math.min(currentIndex + 1, currentRows.length - 1));
        return;
      }
      if (key === 'ArrowUp') {
        focusRow(currentIndex < 0 ? currentRows.length - 1 : Math.max(currentIndex - 1, 0));
        return;
      }
      if (currentIndex < 0 || currentIndex >= currentRows.length) return;

      const row = currentRows[currentIndex];
      const nextRow = currentRows[currentIndex + 1];
      const hasVisibleChild = Boolean(nextRow && nextRow.depth > row.depth);

      if (key === 'ArrowRight') {
        if (row.kind === 'collection') {
          const collection = collectionsByUidRef.current.get(row.collectionUid);
          if (!collection) return;
          if (collection.collapsed) {
            if (collection.mountStatus !== 'mounted' && collection.mountStatus !== 'mounting') {
              dispatch(
                mountCollection({
                  collectionUid: collection.uid,
                  collectionPathname: collection.pathname,
                  brunoConfig: collection.brunoConfig
                })
              );
            }
            dispatch(expandCollection(collection.uid));
            return;
          }
          if (hasVisibleChild) focusRow(currentIndex + 1);
          return;
        }

        if (row.kind === 'folder' || row.kind === 'request') {
          const item = itemsByUidRef.current.get(row.itemUid);
          if (!item) return;
          const isFolder = row.kind === 'folder';
          const hasExamples =
            !isFolder && item.type === 'http-request' && Array.isArray(item.examples) && item.examples.length > 0;
          const isCollapsed = isCollectionItemCollapsed(item);
          if ((isFolder || hasExamples) && isCollapsed) {
            dispatch(expandItem({ itemUid: row.itemUid, collectionUid: row.collectionUid }));
            return;
          }
          if (hasVisibleChild) focusRow(currentIndex + 1);
        }
        return;
      }

      if (key === 'ArrowLeft') {
        if (row.kind === 'collection') {
          const collection = collectionsByUidRef.current.get(row.collectionUid);
          if (collection && !collection.collapsed) {
            dispatch(collapseCollection(collection.uid));
          }
          return;
        }

        if (row.kind === 'folder' || row.kind === 'request') {
          const item = itemsByUidRef.current.get(row.itemUid);
          if (item) {
            const isFolder = row.kind === 'folder';
            const hasExamples =
              !isFolder && item.type === 'http-request' && Array.isArray(item.examples) && item.examples.length > 0;
            const isCollapsed = isCollectionItemCollapsed(item);
            if ((isFolder || hasExamples) && !isCollapsed && hasVisibleChild) {
              dispatch(collapseItem({ itemUid: row.itemUid, collectionUid: row.collectionUid }));
              return;
            }
          }
        }

        // 回到父行：向上找到第一个深度更小的可见行
        for (let i = currentIndex - 1; i >= 0; i -= 1) {
          if (currentRows[i].depth < row.depth) {
            focusRow(i);
            break;
          }
        }
      }
    },
    [dispatch, focusRow]
  );
};

export default useSidebarTreeKeyboardNavigation;
