import type { Bench, ClosedBench, Tab } from '../../api/gen/api';
import { listBenches, quietColor } from './overview';

const tab = (title: string): Tab =>
  ({ id: `t-${title}`, title, name: null, kind: { type: 'Terminal' }, panes: [], layout: null, activePane: null }) as unknown as Tab;

const running = (name: string, parked = false): Bench =>
  ({ id: `b-${name}`, name, color: '#5CB2FF', cwd: '/', tabs: [tab(name)], activeTab: '', shown: true, parked }) as Bench;

const closed = (name: string, parked = false): ClosedBench => ({ name, color: '#FF9A5A', cwd: '/', tabs: [tab(name)], saved: 0, parked });

describe('listBenches', () => {
  const state = {
    benches: [running('api', true), running('web')],
    closed: [closed('old', true), closed('new')],
  };
  const names = (q: string, hideParked: boolean) => {
    const l = listBenches(state, q, hideParked);
    return { benches: l.benches.map((b) => b.name), closed: l.closed.map((b) => b.name), hidden: l.hiddenParked };
  };

  it('lists every bench, parked ones too, with the filter off', () => {
    expect(names('', false)).toEqual({ benches: ['api', 'web'], closed: ['old', 'new'], hidden: 0 });
  });

  it('hides parked benches unless they run', () => {
    expect(names('', true)).toEqual({ benches: ['api', 'web'], closed: ['new'], hidden: 1 });
  });

  it('counts only the parked benches the text filter would have shown', () => {
    expect(names('ne', true)).toEqual({ benches: [], closed: ['new'], hidden: 0 });
    expect(names('OLD', true)).toEqual({ benches: [], closed: [], hidden: 1 });
    expect(names('OLD', false)).toEqual({ benches: [], closed: ['old'], hidden: 0 });
  });

  it('takes a workspace not known yet', () => {
    expect(listBenches(undefined, '', true)).toEqual({ benches: [], closed: [], hiddenParked: 0 });
  });
});

describe('quietColor', () => {
  it('dims by alpha, not opacity', () => {
    expect(quietColor('#5CB2FF')).toBe('color-mix(in srgb, #5CB2FF 45%, transparent)');
  });
});
