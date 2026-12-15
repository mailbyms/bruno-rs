/**
 * 导入重名检测：收集当前工作区里已存在的集合名，供导入弹窗决定是否先提示。
 * 同时覆盖已加载集合（可能刚重命名还没写进工作区条目）与工作区条目里的名字。
 */

export const getExistingCollectionNames = ({ collections = [], workspaces = [], activeWorkspace } = {}) => {
  const names = new Set();
  const scratchUids = new Set((workspaces || []).map((w) => w?.scratchCollectionUid).filter(Boolean));

  (collections || []).forEach((collection) => {
    if (!collection?.name || scratchUids.has(collection.uid)) return;
    names.add(collection.name);
  });

  (activeWorkspace?.collections || []).forEach((entry) => {
    if (entry?.name) names.add(entry.name);
  });

  return Array.from(names);
};

export const findDuplicateCollectionNames = (candidateNames = [], existingNames = []) => {
  const existing = new Set(
    (existingNames || [])
      .map((name) => String(name).trim().toLowerCase())
      .filter(Boolean)
  );
  const duplicates = new Set();
  (candidateNames || []).forEach((name) => {
    if (!name) return;
    const normalized = String(name).trim().toLowerCase();
    if (existing.has(normalized)) duplicates.add(String(name).trim());
  });
  return Array.from(duplicates);
};
