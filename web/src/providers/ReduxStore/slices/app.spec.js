import reducer, { updatePreferences } from './app';

// Beta 功能开关已彻底移除。旧 preferences.json 里可能残留 beta 字段，
// updatePreferences 在把偏好放进 store 时丢掉它，下次保存即从磁盘消失。
describe('app.slice / updatePreferences', () => {
  it('丢弃旧偏好里的 beta 字段', () => {
    const state = reducer(
      undefined,
      updatePreferences({ beta: { 'mock-server': true, 'openapi-sync': true }, font: {} })
    );

    expect('beta' in state.preferences).toBe(false);
    expect(state.preferences).not.toHaveProperty('beta');
  });

  it('保留其它偏好并补齐 font 默认值', () => {
    const state = reducer(
      undefined,
      updatePreferences({ beta: { 'mock-server': true }, theme: 'dark' })
    );

    expect(state.preferences.theme).toBe('dark');
    expect(state.preferences.font.codeFontSize).toBe(12);
  });

  it('没有 beta 字段时不额外改写', () => {
    const state = reducer(undefined, updatePreferences({ theme: 'light' }));

    expect(state.preferences.theme).toBe('light');
    expect('beta' in state.preferences).toBe(false);
  });
});
