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
          { key: '/home/you/app|worktree|src/a.rs', path: 'src/a.rs', layer: 'uncommitted', status: 'M', viewed: false, diff: { hunks: [] } },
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
  afterEach(() => TestBed.resetTestingModule());

  it('marks a repository outside the tab, and counts the changes', async () => {
    const { f, counts } = await open(new FakeStore());
    const el = f.nativeElement as HTMLElement;
    const headings = [...el.querySelectorAll('h3.repo')].map((h) => [...h.querySelectorAll('span')].map((s) => s.textContent?.trim()));
    expect(headings).toEqual([['~/app'], ['~/site', "outside this tab's folders"]]);
    expect(counts).toEqual([3]);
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
});
