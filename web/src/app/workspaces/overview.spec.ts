import { signal } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';
import type { Bench, Call, ClosedBench, Reply, Tab, WorkspaceInfo, WorkspaceState } from '../../api/gen/api';
import { WorkspacesStore } from '../../api/workspaces.store';
import { Dialogs, type ConfirmOptions } from '../../ui/dialog';
import { Overview, SUITE_ONLY_KEY, listBenches, quietColor, suiteTip } from './overview';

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
    expect(listBenches(undefined, '', true, true)).toEqual({ benches: [], closed: [], hiddenParked: 0, hiddenOutside: 0 });
  });
});

describe('listBenches with This suite only', () => {
  const state = {
    benches: [running('api'), running('web')],
    closed: [closed('docs'), closed('old', true), closed('blog')],
    suites: [{ name: 'work', benches: ['api', 'docs', 'old'] }],
    suite: 'work',
  };
  const names = (suiteOnly: boolean, hideParked = false, suite: string | null = 'work') => {
    const l = listBenches({ ...state, suite }, '', hideParked, suiteOnly);
    return { benches: l.benches.map((b) => b.name), closed: l.closed.map((b) => b.name), parked: l.hiddenParked, outside: l.hiddenOutside };
  };

  it('leaves out closed benches outside the suite, keeping every running one', () => {
    expect(names(true)).toEqual({ benches: ['api', 'web'], closed: ['docs', 'old'], parked: 0, outside: 1 });
    expect(names(false)).toEqual({ benches: ['api', 'web'], closed: ['docs', 'old', 'blog'], parked: 0, outside: 0 });
  });

  it('goes with Hide parked benches, each counting its own', () => {
    expect(names(true, true)).toEqual({ benches: ['api', 'web'], closed: ['docs'], parked: 1, outside: 1 });
  });

  it('leaves nothing out with no suite current', () => {
    expect(names(true, false, null).closed).toEqual(['docs', 'old', 'blog']);
    expect(names(true, false, 'gone').closed).toEqual(['docs', 'old', 'blog']);
  });
});

describe('suiteTip', () => {
  it('names the benches, or says there are none', () => {
    expect(suiteTip({ name: 'work', benches: ['api', 'web', 'docs'] })).toBe('api, web and docs');
    expect(suiteTip({ name: 'empty' })).toBe('No benches in it yet');
  });
});

describe('quietColor', () => {
  it('dims by alpha, not opacity', () => {
    expect(quietColor('#5CB2FF')).toBe('color-mix(in srgb, #5CB2FF 45%, transparent)');
  });
});

/** A nexus with one workspace and what was asked of it. */
class FakeStore {
  readonly calls: Call[] = [];
  readonly loaded = signal(true);
  readonly connected = signal(true);
  readonly workspaces = signal<WorkspaceInfo[]>([{ id: 'w', name: 'devbox', online: true, seen: 0, policy: 'full', version: '0.1.0' }]);
  readonly states = signal<Record<string, WorkspaceState>>({
    w: {
      host: 'devbox',
      benches: [running('api'), running('web'), running('docs'), { ...running('gone'), closing: true }],
      closed: [closed('blog'), closed('notes')],
      suites: [
        { name: 'work', benches: ['api', 'web', 'docs', 'notes'] },
        { name: 'home', benches: ['blog', 'notes'] },
      ],
      suite: 'work',
    },
  });
  state(ws: string): WorkspaceState | undefined {
    return this.states()[ws];
  }
  canChange(ws: string): boolean {
    return this.workspaces().find((w) => w.id === ws)?.policy === 'full';
  }
  async call(_ws: string, call: Call): Promise<unknown> {
    return call.type === 'Previews' ? [] : undefined;
  }
  async request(_ws: string, call: Call): Promise<Reply> {
    this.calls.push(call);
    return { type: 'Done' };
  }
}

async function settle(f: { detectChanges(): void; whenStable(): Promise<unknown> }): Promise<void> {
  for (let i = 0; i < 4; i++) {
    f.detectChanges();
    await f.whenStable();
    await new Promise((r) => setTimeout(r));
  }
}

async function open(store: FakeStore, answer = true) {
  const asked: ConfirmOptions[] = [];
  TestBed.configureTestingModule({
    providers: [
      provideRouter([]),
      { provide: WorkspacesStore, useValue: store },
      {
        provide: Dialogs,
        useValue: {
          confirm: async (o: ConfirmOptions) => {
            asked.push(o);
            return answer;
          },
        },
      },
    ],
  });
  const f = TestBed.createComponent(Overview);
  await settle(f);
  const el = f.nativeElement as HTMLElement;
  return { f, el, asked };
}

const chips = (el: HTMLElement) => [...el.querySelectorAll<HTMLButtonElement>('.suites button')];
const chip = (el: HTMLElement, label: string) => {
  const b = chips(el).find((x) => x.textContent?.trim() === label);
  if (!b) throw new Error(`no ${label} chip`);
  return b;
};
const suiteOnlyButton = (el: HTMLElement) =>
  [...el.querySelectorAll<HTMLButtonElement>('.head button')].find((b) => b.getAttribute('aria-label')?.startsWith('This suite only'));
const benchNames = (el: HTMLElement) => [...el.querySelectorAll('.bench-name')].map((n) => n.textContent?.trim());

describe('Overview: suites', () => {
  beforeEach(() => localStorage.clear());
  afterEach(() => TestBed.resetTestingModule());

  it('lists All Benches and each suite, the current one marked', async () => {
    const { el } = await open(new FakeStore());
    expect(el.querySelector('.suites')?.getAttribute('aria-label')).toBe('Switch Suite');
    expect(chips(el).map((b) => [b.textContent?.trim(), b.getAttribute('aria-pressed')])).toEqual([
      ['All Benches', 'false'],
      ['work', 'true'],
      ['home', 'false'],
    ]);
    expect(chip(el, 'work').classList).toContain('on');
  });

  it('asks before closing, naming the benches, then switches', async () => {
    const store = new FakeStore();
    const { f, el, asked } = await open(store);
    chip(el, 'home').click();
    await settle(f);
    expect(asked).toEqual([
      {
        title: 'Close 3 benches: api, web and docs?',
        body: "Each is saved, then what runs in it stops and its teardown runs; the suite's closed benches open.",
        ok: 'Close 3 Benches and Switch',
        danger: true,
      },
    ]);
    expect(store.calls).toEqual([{ type: 'SwitchSuite', content: { suite: 'home' } }]);
  });

  it('names one bench as one', async () => {
    const store = new FakeStore();
    store.states.update((s) => ({ w: { ...s['w']!, suites: [...s['w']!.suites!, { name: 'two', benches: ['api', 'web'] }] } }));
    const { f, el, asked } = await open(store);
    chip(el, 'two').click();
    await settle(f);
    expect([asked[0]?.title, asked[0]?.ok]).toEqual(['Close 1 bench: docs?', 'Close 1 Bench and Switch']);
  });

  it('switches nothing when the question is turned down', async () => {
    const store = new FakeStore();
    const { f, el, asked } = await open(store, false);
    chip(el, 'home').click();
    await settle(f);
    expect(asked.length).toBe(1);
    expect(store.calls).toEqual([]);
  });

  it('switches at once when nothing closes, and All Benches sends none', async () => {
    const store = new FakeStore();
    const { f, el, asked } = await open(store);
    chip(el, 'work').click();
    await settle(f);
    chip(el, 'All Benches').click();
    await settle(f);
    expect(asked).toEqual([]);
    expect(store.calls).toEqual([
      { type: 'SwitchSuite', content: { suite: 'work' } },
      { type: 'SwitchSuite', content: { suite: null } },
    ]);
  });

  it('only shows the current suite on a view-only workspace', async () => {
    const store = new FakeStore();
    store.workspaces.update((l) => l.map((w) => ({ ...w, policy: 'view' as const })));
    const { el } = await open(store);
    expect(chips(el)).toEqual([]);
    expect(el.querySelector('.suites .chip')?.textContent?.trim()).toBe('work');
  });

  it('shows no switcher for a workspace without suites', async () => {
    const store = new FakeStore();
    store.states.update((s) => ({ w: { ...s['w']!, suites: [], suite: null } }));
    const { el } = await open(store);
    expect(el.querySelector('.suites')).toBeNull();
    expect(suiteOnlyButton(el)).toBeUndefined();
  });

  it('This suite only leaves closed benches outside the suite out, and is remembered', async () => {
    const { f, el } = await open(new FakeStore());
    expect(benchNames(el)).toEqual(['api', 'web', 'docs', 'gone', 'blog', 'notes']);
    const toggle = suiteOnlyButton(el)!;
    expect(toggle.getAttribute('aria-pressed')).toBe('false');
    toggle.click();
    await settle(f);
    expect(benchNames(el)).toEqual(['api', 'web', 'docs', 'gone', 'notes']);
    expect(toggle.getAttribute('aria-pressed')).toBe('true');
    expect(localStorage.getItem(SUITE_ONLY_KEY)).toBe('1');

    TestBed.resetTestingModule();
    const again = await open(new FakeStore());
    expect(benchNames(again.el)).toEqual(['api', 'web', 'docs', 'gone', 'notes']);
  });

  it('offers This suite only only while a suite is current', async () => {
    const store = new FakeStore();
    store.states.update((s) => ({ w: { ...s['w']!, suite: null } }));
    localStorage.setItem(SUITE_ONLY_KEY, '1');
    const { el } = await open(store);
    expect(suiteOnlyButton(el)).toBeUndefined();
    expect(benchNames(el)).toEqual(['api', 'web', 'docs', 'gone', 'blog', 'notes']);
  });

  it('says why nothing is listed when only benches outside the suite are left', async () => {
    const store = new FakeStore();
    store.states.update((s) => ({ w: { ...s['w']!, benches: [], closed: [closed('blog')] } }));
    localStorage.setItem(SUITE_ONLY_KEY, '1');
    const { el } = await open(store);
    expect(el.querySelector('.ws .empty')?.textContent?.trim()).toBe(
      'No benches of this suite here: the others are hidden while “This suite only” is on.',
    );
  });
});
