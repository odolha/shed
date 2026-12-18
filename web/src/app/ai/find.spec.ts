import { TestBed } from '@angular/core/testing';
import type { AiEntry } from '../../api/gen/api';
import { AiFindBar, findCount } from './find-bar';
import {
  domMatches,
  findMatches,
  firstFrom,
  foldCase,
  locateHit,
  occurrences,
  sameMatch,
  searchableText,
  segments,
  stepMatch,
} from './find';

const user = (text: string): AiEntry => ({ type: 'User', content: { text } });
const said = (text: string): AiEntry => ({ type: 'Assistant', content: { text } });

const entries: AiEntry[] = [
  user('Fix the tab bar: tabs wrap.'),
  { type: 'Thinking', content: { text: 'tab tab tab' } },
  {
    type: 'Tool',
    content: {
      id: 't',
      name: 'Read',
      summary: 'Read src/tab.rs',
      detail: 'tab',
      result: 'tab tab',
      error: false,
    },
  },
  said('The **Tab** bar wraps because `tab_width` is fixed.\n\n```rust\nlet tab = 1;\n```'),
  { type: 'Note', content: { title: 'Background tab check finished', detail: 'tab tab' } },
  { type: 'Notice', content: { text: 'Turn done · tab', error: false } },
  {
    type: 'Permission',
    content: { request: 'r', tool: 'Bash', summary: 'tab', detail: 'tab' },
  } as AiEntry,
  user('Thanks, and the TAB titles?'),
];

describe('what find searches', () => {
  it('takes the visible text of prompts, answers, tool lines, note titles and notices', () => {
    expect(searchableText(entries[0])).toBe('Fix the tab bar: tabs wrap.');
    expect(searchableText(entries[1])).toBe('');
    expect(searchableText(entries[2])).toBe('Read src/tab.rs');
    expect(searchableText(entries[3])).toContain('```rust');
    expect(searchableText(entries[4])).toBe('Background tab check finished');
    expect(searchableText(entries[5])).toBe('Turn done · tab');
    expect(searchableText(entries[6])).toBe('');
    // A sub-agent's card shows its title, without "Agent:".
    expect(
      searchableText({
        type: 'Tool',
        content: {
          id: 'a',
          name: 'Agent',
          summary: 'Agent: Find the tabs',
          error: false,
          run: { state: 'running' },
        },
      }),
    ).toBe('Find the tabs');
  });

  it('folds case keeping lengths, accents too', () => {
    expect(foldCase('ÉCOLE Tab')).toBe('école tab');
    const odd = 'İx';
    expect(foldCase(odd).length).toBe(odd.length);
    expect(occurrences('Café CAFÉ café', 'café')).toEqual([0, 5, 10]);
    expect(occurrences('Café CAFÉ café', 'café', true)).toEqual([10]);
    expect(occurrences('aaaa', 'aa')).toEqual([0, 2]);
    expect(occurrences('abc', '')).toEqual([]);
  });

  it('counts the matches in order across entries, k-th in each', () => {
    const m = findMatches(entries, 'tab');
    expect(m.map((x) => `${x.entry}:${x.k}`)).toEqual([
      '0:0',
      '0:1',
      '2:0',
      '3:0',
      '3:1',
      '3:2',
      '4:0',
      '5:0',
      '7:0',
    ]);
    expect(findMatches(entries, 'TAB', true).map((x) => x.entry)).toEqual([7]);
    expect(findMatches(entries, '')).toEqual([]);
  });

  it('starts at the first match from the top of the view, else the last', () => {
    const m = findMatches(entries, 'tab');
    expect(firstFrom(m, 0)).toBe(0);
    expect(firstFrom(m, 1)).toBe(2);
    expect(firstFrom(m, 6)).toBe(8);
    expect(firstFrom(m, 99)).toBe(8);
    expect(firstFrom([], 0)).toBe(-1);
  });

  it('steps around the ends', () => {
    expect(stepMatch(0, 3, 1)).toBe(1);
    expect(stepMatch(2, 3, 1)).toBe(0);
    expect(stepMatch(0, 3, -1)).toBe(2);
    expect(stepMatch(-1, 3, -1)).toBe(2);
    expect(stepMatch(-1, 3, 1)).toBe(0);
    expect(stepMatch(0, 0, 1)).toBe(-1);
  });

  it('keeps the current match while entries change', () => {
    const before = findMatches(entries, 'tab');
    const after = findMatches([...entries, user('a tab')], 'tab');
    expect(sameMatch(after, before[3]!)).toBe(3);
    expect(after.length).toBe(before.length + 1);
    expect(sameMatch(findMatches(entries.slice(0, 2), 'tab'), before[3]!)).toBe(-1);
    expect(sameMatch(before, null)).toBe(-1);
  });

  it("finds a search-all hit's message by its role and excerpt, then its nth match", () => {
    const list: AiEntry[] = [
      said('The tab bar is drawn by bench_window.rs.'),
      user('Make the tab bar  wrap on   narrow windows, and the tab titles shorter, as tab tab.'),
      said('Done: the tab bar wraps.'),
    ];
    const m = findMatches(list, 'tab');
    // Whitespace collapsed; the excerpt was cut ("…").
    const hit = { role: 'user', excerpt: 'Make the tab bar wrap on narrow…', nth: 1 };
    expect(m[locateHit(m, list, hit)]).toEqual({ entry: 1, k: 1 });
    // More than it has: its last.
    expect(m[locateHit(m, list, { ...hit, nth: 9 })]).toEqual({ entry: 1, k: 3 });
    expect(
      m[locateHit(m, list, { role: 'assistant', excerpt: 'Done: the tab bar wraps.', nth: 0 })],
    ).toEqual({ entry: 2, k: 0 });
    // Claude's: not your prompt with the same words.
    expect(locateHit(m, list, { role: 'assistant', excerpt: 'Make the tab bar', nth: 0 })).toBe(-1);
    expect(locateHit(m, list, { role: 'user', excerpt: 'Not there', nth: 0 })).toBe(-1);
  });
});

describe('matches in what is drawn', () => {
  const entry = (html: string): HTMLElement => {
    const el = document.createElement('shed-ai-entry');
    el.innerHTML = html;
    return el;
  };
  const texts = (root: HTMLElement, q: string, cs = false) =>
    domMatches(root, q, cs).map((d) => {
      const r = document.createRange();
      r.setStart(d.startNode, d.startOffset);
      r.setEnd(d.endNode, d.endOffset);
      return r.toString();
    });

  it('finds only in the searched parts, across text nodes', () => {
    const el = entry(
      '<div class="meta">tab 14:32</div><div data-find><p>The <strong>Ta</strong>b bar and <code>tab_width</code></p>' +
        '<pre><button data-copy>Copy tab</button><code>let tab = 1;</code></pre></div>',
    );
    expect(texts(el, 'tab')).toEqual(['Tab', 'tab', 'tab']);
    const d = domMatches(el, 'tab')[0]!;
    expect(d.startNode.data).toBe('Ta');
    expect(d.endNode.data).toBe('b bar and ');
    expect([d.startOffset, d.endOffset]).toEqual([0, 1]);
    expect(texts(el, 'Tab', true)).toEqual(['Tab']);
  });

  it('keeps parts apart and in order', () => {
    const el = entry(
      '<span data-find>Read src/ta</span><span>tab</span><span data-find>b.rs tab</span>',
    );
    expect(texts(el, 'tab')).toEqual(['tab']);
    expect(domMatches(el, 'tab')[0]!.startNode.data).toBe('b.rs tab');
    expect(domMatches(entry('<div data-find>nothing</div>'), 'tab')).toEqual([]);
    expect(domMatches(el, '')).toEqual([]);
  });
});

describe('search-all snippets', () => {
  it('cut into plain and marked pieces from their ranges', () => {
    expect(segments('…the tab bar, a tab…', [5, 8, 16, 19])).toEqual([
      { text: '…the ', mark: false },
      { text: 'tab', mark: true },
      { text: ' bar, a ', mark: false },
      { text: 'tab', mark: true },
      { text: '…', mark: false },
    ]);
    expect(segments('tab', [0, 3])).toEqual([{ text: 'tab', mark: true }]);
    // Out of bounds or odd: kept safe.
    expect(segments('abc', [2, 99, 7])).toEqual([
      { text: 'ab', mark: false },
      { text: 'c', mark: true },
    ]);
    expect(segments('abc', [])).toEqual([{ text: 'abc', mark: false }]);
  });
});

describe('the find bar', () => {
  it('says how many', () => {
    expect(findCount('', -1, 0)).toBe('');
    expect(findCount('tab', -1, 0)).toBe('No matches');
    expect(findCount('tab', 2, 12)).toBe('3 of 12');
    expect(findCount('tab', -1, 1)).toBe('1 match');
  });

  it('steps with Enter, Shift+Enter and the arrows, closes with Escape', () => {
    const f = TestBed.createComponent(AiFindBar);
    f.componentRef.setInput('query', 'tab');
    f.componentRef.setInput('count', 12);
    f.componentRef.setInput('current', 2);
    f.detectChanges();
    const el = f.nativeElement as HTMLElement;
    expect(el.querySelector('.count')?.textContent?.trim()).toBe('3 of 12');
    const steps: number[] = [];
    let closed = 0;
    f.componentInstance.step.subscribe((d) => steps.push(d));
    f.componentInstance.closed.subscribe(() => closed++);
    const field = el.querySelector('input') as HTMLInputElement;
    const key = (k: string, shiftKey = false) =>
      field.dispatchEvent(new KeyboardEvent('keydown', { key: k, shiftKey, cancelable: true }));
    key('Enter');
    key('Enter', true);
    key('ArrowDown');
    key('ArrowUp');
    expect(steps).toEqual([1, -1, 1, -1]);
    key('Escape');
    expect(closed).toBe(1);
  });

  it('types into the query and toggles case', () => {
    const f = TestBed.createComponent(AiFindBar);
    f.detectChanges();
    const el = f.nativeElement as HTMLElement;
    const field = el.querySelector('input') as HTMLInputElement;
    field.value = 'Bench';
    field.dispatchEvent(new Event('input'));
    expect(f.componentInstance.query()).toBe('Bench');
    f.componentRef.setInput('count', 0);
    f.detectChanges();
    expect(el.querySelector('.count')?.textContent?.trim()).toBe('No matches');
    const aa = [...el.querySelectorAll('button')].find((b) => b.textContent?.trim() === 'Aa')!;
    expect(aa.getAttribute('aria-pressed')).toBe('false');
    aa.click();
    f.detectChanges();
    expect(f.componentInstance.caseSensitive()).toBe(true);
    expect(aa.getAttribute('aria-pressed')).toBe('true');
  });
});
