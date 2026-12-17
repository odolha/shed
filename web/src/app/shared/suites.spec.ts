import type { Bench, Suite } from '../../api/gen/api';
import { closedBySwitch, currentSuite, inSuite, nameList } from './suites';

const bench = (name: string, closing = false): Bench =>
  ({ id: `b-${name}`, name, color: '#5CB2FF', cwd: '/', tabs: [], activeTab: '', shown: true, closing }) as Bench;

const suites: Suite[] = [
  { name: 'work', benches: ['api', 'web'] },
  { name: 'home', benches: ['blog'] },
  { name: 'empty' },
];

describe('currentSuite', () => {
  it('finds the current suite by name', () => {
    expect(currentSuite({ suites, suite: 'home' })).toEqual(suites[1]);
  });

  it('is none for All Benches, a suite no longer there, or no state', () => {
    expect(currentSuite({ suites, suite: null })).toBeUndefined();
    expect(currentSuite({ suites })).toBeUndefined();
    expect(currentSuite({ suites, suite: 'gone' })).toBeUndefined();
    expect(currentSuite(undefined)).toBeUndefined();
  });
});

describe('inSuite', () => {
  it('goes by name, and takes a suite without benches', () => {
    expect(inSuite(suites[0]!, 'web')).toBe(true);
    expect(inSuite(suites[0]!, 'blog')).toBe(false);
    expect(inSuite(suites[2]!, 'web')).toBe(false);
  });
});

describe('closedBySwitch', () => {
  const state = { benches: [bench('api'), bench('docs'), bench('blog'), bench('old', true)], suites };
  const names = (suite: string | null) => closedBySwitch(state, suite).map((b) => b.name);

  it('closes the running benches outside the suite, not those closing already', () => {
    expect(names('work')).toEqual(['docs', 'blog']);
    expect(names('home')).toEqual(['api', 'docs']);
    expect(names('empty')).toEqual(['api', 'docs', 'blog']);
  });

  it('closes nothing for All Benches, a suite not there, or no state', () => {
    expect(names(null)).toEqual([]);
    expect(names('gone')).toEqual([]);
    expect(closedBySwitch(undefined, 'work')).toEqual([]);
  });
});

describe('nameList', () => {
  it('lists names as a sentence does', () => {
    expect(nameList([])).toBe('');
    expect(nameList(['api'])).toBe('api');
    expect(nameList(['api', 'web'])).toBe('api and web');
    expect(nameList(['api', 'web', 'docs'])).toBe('api, web and docs');
  });
});
