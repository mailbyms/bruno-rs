import { coerceEnvColor } from 'utils/environments';
import {
  buildReviewItems,
  detectEnvironmentFormat,
  ENV_FORMAT,
  ENV_STATUS,
  initialResolutions,
  initialSelection,
  NON_ENVIRONMENT_ERROR,
  RESOLUTION_TYPES
} from './utils';

describe('detectEnvironmentFormat', () => {
  it('accepts a Postman environment with an id and values', () => {
    const data = { id: 'env-1', name: 'dev', values: [{ key: 'url', value: 'http://localhost' }] };

    expect(detectEnvironmentFormat(data)).toBe(ENV_FORMAT.POSTMAN);
  });

  it('accepts a Postman environment without an id when the scope is marked', () => {
    const data = { name: 'dev', values: [], _postman_variable_scope: 'environment' };

    expect(detectEnvironmentFormat(data)).toBe(ENV_FORMAT.POSTMAN);
  });

  it('rejects a Postman collection with a precise format instead of treating it as a Bruno environment', () => {
    const data = {
      info: { name: 'dev', schema: 'https://schema.getpostman.com/json/collection/v2.1.0/collection.json' },
      item: [{ name: 'login', request: { url: 'http://localhost/login' } }]
    };

    expect(detectEnvironmentFormat(data)).toBe(ENV_FORMAT.COLLECTION);
    expect(NON_ENVIRONMENT_ERROR).toMatch(/collection file, not an environment file/);
  });

  it('keeps Bruno environment exports on the Bruno path', () => {
    expect(detectEnvironmentFormat({ info: { type: 'bruno-environment' }, environments: [] })).toBe(ENV_FORMAT.BRUNO);
    expect(detectEnvironmentFormat({ name: 'dev', variables: [] })).toBe(ENV_FORMAT.BRUNO);
  });
});

describe('coerceEnvColor', () => {
  it.each([
    ['a hex colour', '#CE4F3B'],
    ['a short hex', '#fff'],
    ['a named colour', 'red'],
    ['an rgb colour', 'rgb(1, 2, 3)'],
    ['an rgba colour', 'rgba(1, 2, 3, 0.5)'],
    ['an hsl colour', 'hsl(120, 50%, 50%)']
  ])('keeps %s', (_label, color) => {
    expect(coerceEnvColor(color)).toBe(color);
  });

  it.each([
    ['a word that is not a colour', 'notacolor'],
    ['a truncated hex', '#12345'],
    ['a value carrying a css injection', 'blue;background:url(x)'],
    ['an empty string', ''],
    ['whitespace only', '   '],
    ['a number', 123],
    ['an object', {}],
    ['null', null],
    ['undefined', undefined]
  ])('drops %s', (_label, color) => {
    expect(coerceEnvColor(color)).toBeUndefined();
  });
});

describe('buildReviewItems', () => {
  const env = (name, extra = {}) => ({ name, fileName: `${name}.json`, ...extra });

  it('marks an environment whose name is free as new', () => {
    const [item] = buildReviewItems({ valid: [env('dev')], existingNames: ['prod'] });

    expect(item).toMatchObject({ name: 'dev', status: ENV_STATUS.NEW, id: 'env-0' });
  });

  it('marks an environment whose name is taken as a duplicate, ignoring case and padding', () => {
    const [item] = buildReviewItems({ valid: [env('  DEV  ')], existingNames: ['dev'] });

    expect(item.status).toBe(ENV_STATUS.DUPLICATE);
  });

  it('puts importable rows before failed ones and gives every row a distinct id', () => {
    const items = buildReviewItems({
      valid: [env('dev'), env('prod')],
      invalid: [{ fileName: 'broken.json', error: 'Unable to parse JSON' }],
      existingNames: []
    });

    expect(items.map((item) => [item.id, item.status])).toEqual([
      ['env-0', ENV_STATUS.NEW],
      ['env-1', ENV_STATUS.NEW],
      ['env-2', ENV_STATUS.INVALID]
    ]);
    expect(new Set(items.map((item) => item.id)).size).toBe(items.length);
  });

  it('demotes an environment whose name never went through coercion', () => {
    const items = buildReviewItems({ valid: [env('dev'), { name: 123, fileName: 'odd.json' }], existingNames: [] });

    expect(items.map((item) => item.status)).toEqual([ENV_STATUS.NEW, ENV_STATUS.INVALID]);
    expect(items[1]).toMatchObject({ fileName: 'odd.json', error: 'Could not be read' });
  });

  it('survives a null entry among the importable environments', () => {
    const items = buildReviewItems({ valid: [env('dev'), null, env('prod')], existingNames: [] });

    expect(items.map((item) => item.status)).toEqual([ENV_STATUS.NEW, ENV_STATUS.NEW, ENV_STATUS.INVALID]);
    expect(items[2]).toMatchObject({ fileName: 'Unknown', error: 'Could not be read' });
  });

  it('survives a null entry among the failures, which sits outside the loop', () => {
    const items = buildReviewItems({ valid: [env('dev')], invalid: [null], existingNames: [] });

    expect(items.map((item) => item.status)).toEqual([ENV_STATUS.NEW, ENV_STATUS.INVALID]);
    expect(items[1]).toMatchObject({ fileName: 'Unknown' });
  });

  it('survives an environment that throws while being classified', () => {
    const exploding = { fileName: 'boom.json', get name() { throw new Error('boom'); } };
    const items = buildReviewItems({ valid: [exploding, env('prod')], existingNames: [] });

    expect(items.map((item) => item.status)).toEqual([ENV_STATUS.NEW, ENV_STATUS.INVALID]);
    expect(items[1]).toMatchObject({ fileName: 'boom.json', error: 'Could not be read' });
  });

  it('returns nothing for an empty import', () => {
    expect(buildReviewItems({})).toEqual([]);
  });
});

describe('initialSelection / initialResolutions', () => {
  const items = [
    { id: 'env-0', status: ENV_STATUS.NEW },
    { id: 'env-1', status: ENV_STATUS.DUPLICATE },
    { id: 'env-2', status: ENV_STATUS.INVALID }
  ];

  it('ticks everything importable and nothing that failed', () => {
    expect([...initialSelection(items)]).toEqual(['env-0', 'env-1']);
  });

  it('defaults every conflict to landing as a new environment', () => {
    expect([...initialResolutions(items)]).toEqual([['env-1', RESOLUTION_TYPES.CREATE_NEW]]);
  });
});
