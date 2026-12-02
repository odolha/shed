import { TestBed } from '@angular/core/testing';
import type { Call, FileContent, Reply } from '../../api/gen/api';
import { WorkspacesStore } from '../../api/workspaces.store';
import { Downloads } from './download';
import { FileView } from './file-view';

/** A workspace with one file of each kind, and what was asked of it. */
class FakeStore {
  readonly calls: Call[] = [];
  files: Record<string, string> = {
    'README.md': '# Title\n\nHello **world**, see [the guide](docs/guide.md#keys).\n\n```mermaid\ngraph TD; A-->B\n```\n',
    'src/main.rs': 'fn main() {}\n',
  };
  /** Files that cannot be shown, by size. */
  binaries: Record<string, number> = { 'docs/manual.pdf': 52_000, 'logo.svg': 3_000_000, 'page.html': 2_500_000 };
  canChange(): boolean {
    return true;
  }
  async call(_ws: string, call: Call): Promise<Reply['content']> {
    this.calls.push(call);
    switch (call.type) {
      case 'ReadFile': {
        const big = this.binaries[call.content.path];
        if (big !== undefined) {
          const f: FileContent = { path: call.content.path, kind: call.content.path.endsWith('.pdf') ? 'binary' : 'tooLarge', size: big };
          return f;
        }
        const text = this.files[call.content.path] ?? '';
        const f: FileContent = { path: call.content.path, kind: 'text', text, lang: null, highlights: [], size: text.length };
        return f;
      }
      case 'RenderMarkdownPicture':
        return { picture: { mediaType: 'image/png', data: 'iVBORw0KGgo=' }, width: 120, height: 40 };
      case 'HighlightCode':
        return call.content.blocks.map(() => []);
      default:
        return undefined;
    }
  }
}

async function open(store: FakeStore, path: string) {
  TestBed.configureTestingModule({ providers: [{ provide: WorkspacesStore, useValue: store }] });
  const f = TestBed.createComponent(FileView);
  f.componentRef.setInput('workspace', 'w');
  f.componentRef.setInput('tab', 't');
  f.componentRef.setInput('path', path);
  await settle(f);
  return f;
}

async function settle(f: { detectChanges(): void; whenStable(): Promise<unknown> }): Promise<void> {
  for (let i = 0; i < 4; i++) {
    f.detectChanges();
    await f.whenStable();
    await new Promise((r) => setTimeout(r));
  }
}

function button(el: HTMLElement, label: string): HTMLButtonElement {
  const b = [...el.querySelectorAll<HTMLButtonElement>('button[aria-pressed]')].find((x) => x.textContent?.includes(label));
  if (!b) throw new Error(`no ${label} button`);
  return b;
}

describe('FileView with a Markdown file', () => {
  afterEach(() => TestBed.resetTestingModule());

  it('opens in View, and Edit shows unsaved edits in View', async () => {
    const store = new FakeStore();
    const f = await open(store, 'README.md');
    const el = f.nativeElement as HTMLElement;
    expect(el.querySelector('shed-md-view h1')?.textContent?.trim()).toBe('Title');
    expect(el.querySelector('shed-md-view .b')?.textContent).toBe('world');
    expect(el.querySelector('textarea')).toBeNull();
    expect(button(el, 'View').getAttribute('aria-pressed')).toBe('true');
    // The diagram was drawn by the workspace, in this view's width.
    const draw = store.calls.find((c) => c.type === 'RenderMarkdownPicture');
    expect(draw?.content).toMatchObject({ tab: 't', kind: 'mermaid', source: 'graph TD; A-->B' });
    expect(el.querySelector<HTMLImageElement>('shed-md-view figure img')?.src).toContain('data:image/png;base64,');

    button(el, 'Edit').click();
    await settle(f);
    const area = el.querySelector('textarea')!;
    expect(area.value).toContain('# Title');
    area.value = '# Changed\n\nNew text.\n';
    area.dispatchEvent(new Event('input'));
    await settle(f);
    button(el, 'View').click();
    await settle(f);
    expect(el.querySelector('shed-md-view h1')?.textContent?.trim()).toBe('Changed');
    expect(el.textContent).toContain('Unsaved');
    // Nothing was written.
    expect(store.calls.some((c) => c.type === 'WriteFile')).toBe(false);
  });

  it('remembers the mode per file for the session', async () => {
    const store = new FakeStore();
    let f = await open(store, 'README.md');
    button(f.nativeElement, 'Edit').click();
    await settle(f);
    f.destroy();
    TestBed.resetTestingModule();
    f = await open(store, 'README.md');
    expect((f.nativeElement as HTMLElement).querySelector('textarea')?.value).toContain('# Title');
    expect(button(f.nativeElement, 'Edit').getAttribute('aria-pressed')).toBe('true');
    // Back to View for the next time.
    button(f.nativeElement, 'View').click();
    await settle(f);
  });

  it('links to other files of the project open them', async () => {
    const store = new FakeStore();
    const f = await open(store, 'README.md');
    const opened: unknown[] = [];
    f.componentInstance.openLink.subscribe((o) => opened.push(o));
    const a = [...(f.nativeElement as HTMLElement).querySelectorAll('a')].find((x) => x.textContent === 'the guide')!;
    a.click();
    expect(opened).toEqual([{ path: 'docs/guide.md', anchor: 'keys' }]);
  });

  it('shows a search hit’s line in the text, not yet edited', async () => {
    TestBed.configureTestingModule({ providers: [{ provide: WorkspacesStore, useValue: new FakeStore() }] });
    const f = TestBed.createComponent(FileView);
    f.componentRef.setInput('workspace', 'w');
    f.componentRef.setInput('tab', 't');
    f.componentRef.setInput('path', 'README.md');
    f.componentRef.setInput('line', 3);
    await settle(f);
    const el = f.nativeElement as HTMLElement;
    expect(el.querySelector('shed-md-view')).toBeNull();
    expect(el.querySelector('textarea')).toBeNull();
    expect(el.querySelector('.line.hit')?.textContent).toContain('Hello **world**');
  });

  it('shows other files as text, with no View', async () => {
    const f = await open(new FakeStore(), 'src/main.rs');
    const el = f.nativeElement as HTMLElement;
    expect(el.querySelector('shed-md-view')).toBeNull();
    expect(el.querySelector('button[aria-pressed]')).toBeNull();
    expect(el.textContent).toContain('fn main() {}');
  });
});

describe('FileView with a file it cannot show', () => {
  afterEach(() => TestBed.resetTestingModule());

  function buttons(el: HTMLElement, where: string): string[] {
    return [...el.querySelectorAll<HTMLButtonElement>(`${where} button`)].map((b) => b.textContent?.trim() ?? '');
  }

  it('offers Download and Open for a PDF', async () => {
    const f = await open(new FakeStore(), 'docs/manual.pdf');
    const el = f.nativeElement as HTMLElement;
    expect(el.querySelector('.unshown')?.textContent).toContain('A binary file (51 KB)');
    expect(buttons(el, '.unshown .actions')).toEqual(['Download', 'Open']);
    const downloads = TestBed.inject(Downloads);
    const save = vi.spyOn(downloads, 'save').mockReturnValue(undefined as never);
    const openIt = vi.spyOn(downloads, 'open').mockReturnValue(null);
    [...el.querySelectorAll<HTMLButtonElement>('.unshown .actions button')][0].click();
    [...el.querySelectorAll<HTMLButtonElement>('.unshown .actions button')][1].click();
    expect(save).toHaveBeenCalledWith('w', 't', 'docs/manual.pdf');
    expect(openIt).toHaveBeenCalledWith('w', 't', 'docs/manual.pdf');
  });

  it('offers only Download for kinds that could run as the page (SVG, HTML)', async () => {
    for (const path of ['logo.svg', 'page.html']) {
      const f = await open(new FakeStore(), path);
      const el = f.nativeElement as HTMLElement;
      expect(el.querySelector('.unshown')?.textContent).toContain('A large file');
      expect(buttons(el, '.unshown .actions'), path).toEqual(['Download']);
      f.destroy();
      TestBed.resetTestingModule();
    }
  });

  it('has Download in the header for every file', async () => {
    const f = await open(new FakeStore(), 'src/main.rs');
    expect(buttons(f.nativeElement, '.head')).toContain('Download');
  });
});
