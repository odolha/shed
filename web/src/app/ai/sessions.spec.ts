import { TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';
import type { AiFound, AiSession, Call } from '../../api/gen/api';
import { WorkspacesStore } from '../../api/workspaces.store';
import type { FindTarget } from './find';
import { AiSessionsPanel, SEARCH_DELAY, deleteBody, forkLabel, forksOf, laterSessions } from './sessions';

const session = (id: string, parent: string | null, title = id): AiSession => ({
  id,
  title,
  modified: Math.floor(Date.now() / 1000) - 3600,
  branch: null,
  prompts: 3,
  parent,
  depth: parent ? 1 : 0,
  draft: false,
  drafts: 0,
});

describe('deleting a session', () => {
  const all = [
    session('a', null),
    session('b', 'a'),
    session('bb', 'b'),
    session('c', 'a'),
    session('z', null),
  ];

  it('takes the sessions going on from it along', () => {
    expect(
      laterSessions(all, 'a')
        .map((s) => s.id)
        .sort(),
    ).toEqual(['b', 'bb', 'c']);
    expect(laterSessions(all, 'b').map((s) => s.id)).toEqual(['bb']);
    expect(laterSessions(all, 'z')).toEqual([]);
  });

  it('says what goes, and where', () => {
    const body = deleteBody(session('a', null, 'Plan the shelves'), 3);
    expect(body).toContain('“Plan the shelves”');
    expect(body).toContain('3 prompts, and 3 later sessions that continue it.');
    expect(body).toContain("Shed's trash (~/.local/state/shed/ai-trash), kept 30 days");
    expect(deleteBody(session('z', null), 0)).not.toContain('later');
    expect(deleteBody(session('z', null), 1)).toContain('and 1 later session that continues it');
  });
});

describe('forks', () => {
  const fork = (id: string, of: string, title: string, after: number | null): AiSession => ({
    ...session(id, null),
    fork: { of, title, after },
  });
  const all = [session('a', null), session('b', 'a'), fork('f', 'a', 'Plan the shelves', 3), session('fc', 'f'), fork('g', 'gone', '', null)];

  it('stand on their own: deleting the original leaves them', () => {
    expect(laterSessions(all, 'a').map((s) => s.id)).toEqual(['b']);
    expect(laterSessions(all, 'f').map((s) => s.id)).toEqual(['fc']);
    expect(forksOf(all, ['a', 'b'])).toBe(1);
    expect(deleteBody(session('a', null), 1, 1)).toContain('and 1 later session that continues it; the fork made from it stays.');
    expect(deleteBody(session('a', null), 0, 2)).toContain('3 prompts; the 2 forks made from it stay.');
  });

  it('say what they were forked from', () => {
    expect(forkLabel(all[2])).toBe('⑂ fork of “Plan the shelves” · after #3');
    expect(forkLabel(all[4])).toBe('⑂ fork');
    expect(forkLabel(all[0])).toBeNull();
  });
});

describe('searching the conversations\' text', () => {
  const now = Math.floor(Date.now() / 1000);
  const found: AiFound = {
    conversations: [
      {
        session: 's-new',
        title: 'Fix the tab bar',
        modified: now - 300,
        parts: 2,
        hits: [
          { session: 's-old', role: 'user', at: now - 900, text: 'Make the tab bar wrap…', ranges: [9, 12], nth: 0, excerpt: 'Make the tab bar wrap' },
          { session: 's-new', role: 'assistant', at: now - 400, text: '…a tab, then a tab.', ranges: [3, 6, 15, 18], nth: 2, excerpt: 'Done: the tab bar…' },
        ],
        more: true,
      },
    ],
    complete: false,
    read: 50,
    total: 80,
  };

  class FakeStore {
    calls: Call[] = [];
    async call(_ws: string, call: Call): Promise<unknown> {
      this.calls.push(call);
      if (call.type === 'AiSessions') return [];
      if (call.type === 'AiSearch') return call.content.query === 'nothing' ? { conversations: [], complete: true, read: 3, total: 3 } : found;
      throw new Error(`unexpected ${call.type}`);
    }
    async request(_ws: string, call: Call): Promise<unknown> {
      this.calls.push(call);
      return { type: 'Done' };
    }
  }

  async function panel() {
    const store = new FakeStore();
    TestBed.configureTestingModule({ providers: [provideRouter([]), { provide: WorkspacesStore, useValue: store }] });
    const f = TestBed.createComponent(AiSessionsPanel);
    f.componentRef.setInput('workspace', 'w');
    f.componentRef.setInput('tab', 't1');
    f.componentRef.setInput('current', 's-new');
    f.componentRef.setInput('canChange', true);
    await settle(f);
    return { f, store, el: f.nativeElement as HTMLElement };
  }

  async function settle(f: { detectChanges(): void; whenStable(): Promise<unknown> }): Promise<void> {
    for (let i = 0; i < 4; i++) {
      f.detectChanges();
      await f.whenStable();
      await new Promise((r) => setTimeout(r));
    }
  }

  function type(el: HTMLElement, text: string) {
    const field = el.querySelector('input') as HTMLInputElement;
    field.value = text;
    field.dispatchEvent(new Event('input'));
    return field;
  }

  it('searches a while after typing, and shows what it found with the matches marked', async () => {
    const { f, store, el } = await panel();
    const toggle = el.querySelector('button.mode') as HTMLButtonElement;
    expect(toggle.getAttribute('aria-pressed')).toBe('false');
    toggle.click();
    await settle(f);
    expect(toggle.getAttribute('aria-pressed')).toBe('true');
    expect(el.textContent).toContain('Type at least 2 characters');
    type(el, 'tab');
    await settle(f);
    expect(store.calls.some((c) => c.type === 'AiSearch')).toBe(false);
    await new Promise((r) => setTimeout(r, SEARCH_DELAY + 20));
    await settle(f);
    expect(store.calls.filter((c) => c.type === 'AiSearch')).toEqual([{ type: 'AiSearch', content: { tab: 't1', query: 'tab' } }]);
    const head = el.querySelector('.conv-head') as HTMLElement;
    expect(head.textContent).toContain('Fix the tab bar');
    expect(head.textContent).toContain('2 parts');
    const hits = [...el.querySelectorAll<HTMLElement>('.hit')];
    expect(hits.map((h) => h.querySelector('.role')?.textContent?.trim())).toEqual(['You', 'Claude']);
    expect([...hits[1]!.querySelectorAll('mark')].map((m) => m.textContent)).toEqual(['tab', 'tab']);
    expect(hits[1]!.querySelector('.snippet')?.textContent).toBe('…a tab, then a tab.');
    expect(el.textContent).toContain('More matches');
    expect(el.textContent).toContain('Stopped after 50 of 80 conversations');
  });

  it('searches at once on Enter, and says when nothing has it', async () => {
    const { f, store, el } = await panel();
    (el.querySelector('button.mode') as HTMLButtonElement).click();
    await settle(f);
    const field = type(el, 'nothing');
    field.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }));
    await settle(f);
    expect(store.calls.filter((c) => c.type === 'AiSearch').length).toBe(1);
    expect(el.textContent).toContain('No conversation has “nothing”.');
    expect(el.textContent).not.toContain('Stopped after');
  });

  it('opens the session of a hit and asks to find its words there', async () => {
    const { f, store, el } = await panel();
    const targets: (FindTarget | null)[] = [];
    let opened = 0;
    f.componentInstance.findIn.subscribe((t) => targets.push(t));
    f.componentInstance.opened.subscribe(() => opened++);
    (el.querySelector('button.mode') as HTMLButtonElement).click();
    await settle(f);
    type(el, 'tab').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }));
    await settle(f);
    const hits = [...el.querySelectorAll<HTMLElement>('.hit')];
    // Another session than the one shown: opened.
    hits[0]!.click();
    await settle(f);
    expect(targets[0]).toEqual({ session: 's-old', query: 'tab', hit: found.conversations[0]!.hits[0] });
    expect(store.calls.filter((c) => c.type === 'AiOpenSession')).toEqual([{ type: 'AiOpenSession', content: { tab: 't1', session: 's-old' } }]);
    expect(opened).toBe(1);
    // The one shown: only found in.
    hits[1]!.click();
    await settle(f);
    expect(targets[1]?.session).toBe('s-new');
    expect(targets[1]?.hit?.nth).toBe(2);
    expect(store.calls.filter((c) => c.type === 'AiOpenSession').length).toBe(1);
    // The conversation's title: its first hit.
    (el.querySelector('.conv-head') as HTMLElement).click();
    await settle(f);
    expect(targets[2]).toEqual({ session: 's-old', query: 'tab', hit: found.conversations[0]!.hits[0] });
    expect(targets.includes(null)).toBe(false);
  });
});
