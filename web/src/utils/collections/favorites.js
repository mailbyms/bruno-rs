import { normalizePath } from 'utils/common/path';
import { isWindowsOS } from 'utils/common/platform';

/**
 * 收藏集合存放在 preferences.collections.favoritePaths 中。
 * 集合 uid 每次启动重新生成，不能用 uid 持久化；pathname 在重命名前保持稳定，
 * 因此以归一化后的路径作为收藏标识。
 */
export const getFavoriteCollectionKey = (pathname) => {
  const normalized = normalizePath(pathname || '');
  if (!normalized) return '';
  return isWindowsOS() ? normalized.toLowerCase() : normalized;
};

export const getFavoriteCollectionPaths = (preferences) => {
  const list = preferences?.collections?.favoritePaths;
  return Array.isArray(list) ? list.filter(Boolean) : [];
};

export const isCollectionFavorite = (collection, preferences) => {
  const key = getFavoriteCollectionKey(collection?.pathname);
  if (!key) return false;
  return getFavoriteCollectionPaths(preferences).some((pathname) => getFavoriteCollectionKey(pathname) === key);
};

export const toggleCollectionFavorite = (collection, preferences) => {
  const key = getFavoriteCollectionKey(collection?.pathname);
  const current = getFavoriteCollectionPaths(preferences);
  if (!key) return preferences;

  const exists = current.some((pathname) => getFavoriteCollectionKey(pathname) === key);
  const nextPaths = exists
    ? current.filter((pathname) => getFavoriteCollectionKey(pathname) !== key)
    : [...current, collection.pathname];

  return {
    ...(preferences || {}),
    collections: {
      ...(preferences?.collections || {}),
      favoritePaths: nextPaths
    }
  };
};
