import { TestBed } from '@angular/core/testing';
import type { Call, Reply, Review } from '../../api/gen/api';
import { WorkspacesStore } from '../../api/workspaces.store';
import { Dialogs } from '../../ui/dialog';
import { AiReviewView } from './review';

/** A workspace with a review of two repositories (one outside the tab's folders) and what was asked of it. */
class FakeStore {
  readonly calls: Call[] = [];
  review: Review = {
    repos: [
      {
        root: '/home/you/app',
        changes: [
          {
            key: '/home/you/app|worktree|src/a.rs',
            path: 'src/a.rs',
            layer: 'uncommitted',
            status: 'M',
            viewed: false,
            diff: {
              hunks: [
                {
                  header: '@@ -1 +1 @@',
                  lines: [
                    { kind: 'removed', text: 'old', old: 1 },
                    { kind: 'added', text: 'new', new: 1 },
                  ],
                },
              ],
            },
          },
          { key: '/home/you/app|index|src/a.rs', path: 'src/a.rs', layer: 'staged', status: 'M', viewed: false, diff: { hunks: [] } },
        ],
      },
      {
        root: '/home/you/site',
        outside: true,
        changes: [{ key: '/home/you/site|worktree|news.md', path: 'news.md', layer: 'uncommitted', status: 'M', viewed: false, diff: { hunks: [] } }],
      },
    ],
  };
  canChange(): boolean {
    return true;
  }
  async call(_ws: string, call: Call): Promise<Reply['content']> {
    this.calls.push(call);
    switch (call.type) {
      case 'AiReview':
        return this.review;
      case 'AiAsk':
        return `Answer to ${call.content.question}`;
      default:
        return undefined;
    }
  }
  request(ws: string, call: Call): Promise<unknown> {
    return this.call(ws, call);
  }
}

async function settle(f: { detectChanges(): void; whenStable(): Promise<unknown> }): Promise<void> {
  for (let i = 0; i < 4; i++) {
    f.detectChanges();
    await f.whenStable();
    await new Promise((r) => setTimeout(r));
  }
}

function button(el: HTMLElement, label: string, within: ParentNode = el): HTMLButtonElement {
  const b = [...within.querySelectorAll<HTMLButtonElement>('button')].find((x) => x.textContent?.trim().startsWith(label));
  if (!b) throw new Error(`no ${label} button`);
  return b;
}

async function open(store: FakeStore) {
  TestBed.configureTestingModule({
    providers: [
      { provide: WorkspacesStore, useValue: store },
      { provide: Dialogs, useValue: { confirm: async () => true } },
    ],
  });
  const f = TestBed.createComponent(AiReviewView);
  f.componentRef.setInput('workspace', 'w');
  f.componentRef.setInput('tab', 't');
  f.componentRef.setInput('home', '/home/you');
  f.componentRef.setInput('canChange', true);
  const counts: number[] = [];
  f.componentInstance.count.subscribe((n) => counts.push(n));
  await settle(f);
  return { f, counts };
}

describe('AiReviewView', () => {
  beforeEach(() => sessionStorage.clear());
  afterEach(() => TestBed.resetTestingModule());

  it('marks a repository outside the tab, and counts the changes', async () => {
    const { f, counts } = await open(new FakeStore());
    const el = f.nativeElement as HTMLElement;
    const headings = [...el.querySelectorAll('h3.repo')].map((h) => [...h.querySelectorAll('.repo-toggle span, .chip')].map((s) => s.textContent?.trim()));
    expect(headings).toEqual([
      ['app', '~/app'],
      ['site', '~/site', "outside this tab's folders"],
    ]);
    expect(counts).toEqual([3]);
    // Each repository's numbers on its row.
    const numbers = [...el.querySelectorAll('h3.repo .counts')].map((c) => [...c.querySelectorAll('span')].map((x) => x.textContent?.trim()).join(' '));
    expect(numbers).toEqual(['+1 −1 0 of 2 viewed', '0 of 1 viewed']);
  });

  it('closes a repository, and all of them; remembered as it opens again', async () => {
    const { f } = await open(new FakeStore());
    const el = f.nativeElement as HTMLElement;
    const shown = () => [...el.querySelectorAll('section.repo')].map((s) => s.querySelectorAll('article.change').length);
    expect(shown()).toEqual([2, 1]);
    el.querySelector<HTMLButtonElement>('h3.repo .repo-toggle')!.click();
    await settle(f);
    expect(shown()).toEqual([0, 1]);
    expect(el.querySelector('h3.repo .repo-toggle')?.getAttribute('aria-expanded')).toBe('false');

    // Collapse All and Expand All, in the More menu.
    button(el, 'Collapse All').click();
    await settle(f);
    expect(shown()).toEqual([0, 0]);
    button(el, 'Expand All').click();
    await settle(f);
    expect(shown()).toEqual([2, 1]);

    // Closed again when the review opens again in this browser tab's session.
    el.querySelectorAll<HTMLButtonElement>('h3.repo .repo-toggle')[1].click();
    await settle(f);
    TestBed.resetTestingModule();
    const again = await open(new FakeStore());
    const el2 = again.f.nativeElement as HTMLElement;
    expect([...el2.querySelectorAll('section.repo')].map((s) => s.querySelectorAll('article.change').length)).toEqual([2, 0]);
  });

  it('asks about a file in a thread of its own, and about all', async () => {
    const store = new FakeStore();
    const { f } = await open(store);
    const el = f.nativeElement as HTMLElement;
    const first = el.querySelector<HTMLElement>('article.change')!;
    button(el, 'Ask', first.querySelector('header')!).click();
    await settle(f);
    const input = el.querySelector<HTMLInputElement>('shed-ask-thread input')!;
    input.value = 'Why?';
    input.dispatchEvent(new Event('input'));
    await settle(f);
    el.querySelector<HTMLFormElement>('shed-ask-thread form')!.dispatchEvent(new Event('submit'));
    await settle(f);
    const ask = store.calls.find((c) => c.type === 'AiAsk');
    expect(ask?.content).toEqual({ tab: 't', about: '/home/you/app|worktree|src/a.rs', question: 'Why?' });
    expect(el.querySelector('shed-ask-thread .q')?.textContent).toBe('Why?');
    expect(el.querySelector('shed-ask-thread .a')?.textContent).toContain('Answer to Why?');
    // The file's other layer has the same thread; the other file none.
    const counts = [...el.querySelectorAll('article.change > header')].map((h) => h.querySelector('.chip.accent')?.textContent?.trim() ?? '');
    expect(counts).toEqual(['1', '1', '']);

    // Cleared, after asking.
    button(el, 'Clear', el.querySelector('shed-ask-thread')!).click();
    await settle(f);
    expect(store.calls.some((c) => c.type === 'AiForgetAsked' && c.content.about === '/home/you/app|worktree|src/a.rs')).toBe(true);
    expect(el.querySelector('shed-ask-thread .q')).toBeNull();

    // About all the changes.
    button(el, 'Ask About All').click();
    await settle(f);
    expect(el.querySelector('shed-ask-thread')?.textContent).toContain('Ask about all the changes');
  });

  it('keeps what changed meanwhile apart, closed and not counted, and says when less is shown', async () => {
    const store = new FakeStore();
    const app = store.review.repos[0];
    const theirs = { key: '/home/you/app|worktree|notes.txt', path: 'notes.txt', layer: 'uncommitted', status: '?', viewed: false, meanwhile: true, diff: { hunks: [] } };
    store.review = { ...store.review, commands: true, fallback: 'older', repos: [{ ...app, changes: [...app.changes, theirs] }] };
    const { f, counts } = await open(store);
    const el = f.nativeElement as HTMLElement;
    expect(counts).toEqual([2]);
    expect(el.querySelector('.note')?.textContent).toContain('Older session: only files Claude edited itself are shown');
    const toggle = el.querySelector<HTMLButtonElement>('.meanwhile-toggle')!;
    expect(toggle.textContent).toContain('Changed meanwhile, maybe by a command');
    expect(toggle.getAttribute('aria-expanded')).toBe('false');
    const paths = () => [...el.querySelectorAll('article.change > header .mono.ellipsis')].map((p) => p.textContent?.trim());
    expect(paths()).toEqual(['src/a.rs', 'src/a.rs']);
    expect(el.querySelector('h3.repo .counts')?.textContent).toContain('0 of 2 viewed');
    toggle.click();
    await settle(f);
    expect(paths()).toEqual(['src/a.rs', 'src/a.rs', 'notes.txt']);
  });
});
