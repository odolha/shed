import { TestBed } from '@angular/core/testing';
import type { Call, FileBytes } from '../../api/gen/api';
import { WorkspacesStore } from '../../api/workspaces.store';
import { Cancelled, Downloads, fetchPieces, fileName, openableType } from './download';

/** A workspace's answers for one file, as the link gives them. */
function pieces(
  file: Uint8Array,
  opts: { modified?: (offset: number) => number; mediaType?: string } = {},
) {
  const asked: { offset: number; len: number }[] = [];
  const ask = async (offset: number, len: number): Promise<FileBytes> => {
    asked.push({ offset, len });
    const piece = file.subarray(offset, offset + len);
    return {
      data: btoa(String.fromCharCode(...piece)),
      offset,
      size: file.length,
      modified: opts.modified?.(offset) ?? 1000,
      mediaType: opts.mediaType ?? 'application/octet-stream',
      done: offset + piece.length >= file.length,
    };
  };
  return { ask, asked };
}

function bytes(n: number): Uint8Array {
  return Uint8Array.from({ length: n }, (_, i) => (i * 7) % 251);
}

async function collect(file: Uint8Array, chunk: number) {
  const { ask, asked } = pieces(file);
  const parts: Uint8Array[] = [];
  const progress: number[] = [];
  const head = await fetchPieces(ask, (b) => void parts.push(b), {
    chunk,
    onProgress: (d) => progress.push(d),
  });
  const whole = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let at = 0;
  for (const p of parts) {
    whole.set(p, at);
    at += p.length;
  }
  return { head, whole, asked, progress, parts };
}

describe('fetchPieces', () => {
  it('assembles a file across pieces, the last one short', async () => {
    const file = bytes(10);
    const { head, whole, asked, progress } = await collect(file, 4);
    expect(whole).toEqual(file);
    expect(asked.map((a) => a.offset)).toEqual([0, 4, 8]);
    expect(progress).toEqual([4, 8, 10]);
    expect(head.size).toBe(10);
  });

  it('stops at a whole number of pieces without asking for an empty one', async () => {
    const file = bytes(8);
    const { whole, asked } = await collect(file, 4);
    expect(whole).toEqual(file);
    expect(asked.map((a) => a.offset)).toEqual([0, 4]);
  });

  it('takes an empty file in one answer', async () => {
    const { whole, asked, parts, progress } = await collect(new Uint8Array(0), 4);
    expect(whole.length).toBe(0);
    expect(parts.length).toBe(0);
    expect(asked.length).toBe(1);
    expect(progress).toEqual([0]);
  });

  it('says what the file is before writing a byte', async () => {
    const { ask } = pieces(bytes(5), { mediaType: 'application/pdf' });
    const order: string[] = [];
    await fetchPieces(ask, () => void order.push('write'), {
      chunk: 4,
      onHead: (h) => void order.push(`head ${h.size} ${h.mediaType}`),
    });
    expect(order).toEqual(['head 5 application/pdf', 'write', 'write']);
  });

  it('stops when the file changes meanwhile', async () => {
    const { ask } = pieces(bytes(10), { modified: (offset) => (offset === 0 ? 1000 : 2000) });
    await expect(fetchPieces(ask, () => undefined, { chunk: 4 })).rejects.toThrow(
      'The file changed while downloading',
    );
  });

  it('cancels between pieces, asking for no more', async () => {
    const { ask, asked } = pieces(bytes(20));
    const abort = new AbortController();
    const run = fetchPieces(ask, () => (asked.length === 2 ? abort.abort() : undefined), {
      chunk: 4,
      signal: abort.signal,
    });
    await expect(run).rejects.toBeInstanceOf(Cancelled);
    expect(asked.length).toBe(2);
  });
});

describe('what opens in a new tab', () => {
  it('is decided by the name, from a list of safe kinds', () => {
    expect(openableType('docs/Manual.PDF')).toBe('application/pdf');
    expect(openableType('a/b.png')).toBe('image/png');
    expect(openableType('clip.mp4')).toBe('video/mp4');
    expect(openableType('notes.txt')).toBe('text/plain');
    for (const p of [
      'logo.svg',
      'index.html',
      'page.htm',
      'feed.xml',
      'app.js',
      'archive.zip',
      'noext',
      'x.pdf/',
    ]) {
      expect(openableType(p), p).toBeNull();
    }
    expect(fileName('docs/manual.pdf')).toBe('manual.pdf');
  });
});

/** A store answering `ReadFileBytes` from one file. */
function storeFor(file: Uint8Array, mediaType = 'application/pdf') {
  const { ask } = pieces(file, { mediaType });
  const calls: Call[] = [];
  return {
    calls,
    call: async (_ws: string, call: Call) => {
      calls.push(call);
      if (call.type !== 'ReadFileBytes') throw new Error(call.type);
      return ask(call.content.offset ?? 0, Math.min(call.content.len, 4));
    },
  };
}

async function finished(d: { state: () => string }): Promise<void> {
  for (let i = 0; i < 100 && d.state() === 'running'; i++) await new Promise((r) => setTimeout(r));
}

describe('Downloads', () => {
  let created: Blob[];
  let clicked: { href: string; download: string }[];
  let urls: { create: typeof URL.createObjectURL; revoke: typeof URL.revokeObjectURL };

  beforeEach(() => {
    created = [];
    clicked = [];
    urls = { create: URL.createObjectURL, revoke: URL.revokeObjectURL };
    URL.createObjectURL = (b: Blob) => {
      created.push(b);
      return `blob:test/${created.length}`;
    };
    URL.revokeObjectURL = () => undefined;
    vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(function (
      this: HTMLAnchorElement,
    ) {
      clicked.push({ href: this.getAttribute('href') ?? '', download: this.download });
    });
  });

  afterEach(() => {
    vi.restoreAllMocks();
    URL.createObjectURL = urls.create;
    URL.revokeObjectURL = urls.revoke;
    delete (window as { showSaveFilePicker?: unknown }).showSaveFilePicker;
    TestBed.resetTestingModule();
  });

  function service(store: ReturnType<typeof storeFor>): Downloads {
    TestBed.configureTestingModule({ providers: [{ provide: WorkspacesStore, useValue: store }] });
    return TestBed.inject(Downloads);
  }

  it('saves as a Blob, by its name, where the browser picks no file', async () => {
    const file = bytes(10);
    const downloads = service(storeFor(file));
    const d = downloads.save('w', 't', 'docs/manual.pdf');
    expect(downloads.list()).toContain(d);
    await finished(d);
    expect(d.state()).toBe('done');
    expect(d.done()).toBe(10);
    expect(d.size()).toBe(10);
    expect(clicked).toEqual([{ href: 'blob:test/1', download: 'manual.pdf' }]);
    expect(new Uint8Array(await created[0].arrayBuffer())).toEqual(file);
  });

  it('streams to the file picked, and a dismissed dialog cancels quietly', async () => {
    const file = bytes(10);
    const written: Uint8Array[] = [];
    let closed = false;
    const writable = {
      write: async (b: Uint8Array) => void written.push(b),
      close: async () => void (closed = true),
      abort: async () => undefined,
    };
    const picker = vi.fn(async () => ({ createWritable: async () => writable }));
    (window as { showSaveFilePicker?: unknown }).showSaveFilePicker = picker;
    const downloads = service(storeFor(file));
    const d = downloads.save('w', 't', 'media/clip.bin');
    // The dialog was asked for at once, in the click.
    expect(picker).toHaveBeenCalledWith({ suggestedName: 'clip.bin' });
    await finished(d);
    expect(d.state()).toBe('done');
    expect(closed).toBe(true);
    expect(written.map((w) => w.length)).toEqual([4, 4, 2]);
    expect(created.length).toBe(0);

    picker.mockImplementation(async () => {
      throw new DOMException('dismissed', 'AbortError');
    });
    const again = downloads.save('w', 't', 'media/clip.bin');
    await finished(again);
    expect(again.state()).toBe('cancelled');
    expect(again.error()).toBeNull();
    expect(downloads.list()).not.toContain(again);
  });

  it('cancels, saving nothing', async () => {
    const store = storeFor(bytes(40));
    const downloads = service(store);
    const d = downloads.save('w', 't', 'big.bin');
    d.cancel();
    await finished(d);
    expect(d.state()).toBe('cancelled');
    expect(clicked.length).toBe(0);
    expect(store.calls.length).toBeLessThanOrEqual(1);
    expect(downloads.list()).not.toContain(d);
  });

  it('says why a download failed', async () => {
    const downloads = service({
      calls: [],
      call: async () => {
        throw new Error('the file is 3.1 GB: downloads are at most 2 GB');
      },
    });
    const d = downloads.save('w', 't', 'huge.iso');
    await finished(d);
    expect(d.state()).toBe('failed');
    expect(d.error()).toContain('at most 2 GB');
    expect(downloads.list()).toContain(d);
  });

  it('opens a PDF in the tab opened at the click, as a PDF whatever the workspace says', async () => {
    const replaced: string[] = [];
    const win = {
      closed: false,
      opener: {},
      document: { title: '', body: { textContent: '' } },
      location: { replace: (u: string) => void replaced.push(u) },
      close: vi.fn(),
    };
    const open = vi.spyOn(window, 'open').mockImplementation(() => win as unknown as Window);
    const downloads = service(storeFor(bytes(6), 'text/html'));
    const d = downloads.open('w', 't', 'docs/manual.pdf')!;
    expect(open).toHaveBeenCalledTimes(1);
    expect(win.opener).toBeNull();
    await finished(d);
    expect(d.state()).toBe('done');
    expect(replaced).toEqual(['blob:test/1']);
    expect(created[0].type).toBe('application/pdf');
    // Never HTML, SVG and the like.
    expect(downloads.open('w', 't', 'logo.svg')).toBeNull();
    expect(downloads.open('w', 't', 'page.html')).toBeNull();
    expect(open).toHaveBeenCalledTimes(1);
  });

  it('offers a link to open when the browser blocked the tab', async () => {
    vi.spyOn(window, 'open').mockImplementation(() => null);
    const downloads = service(storeFor(bytes(6)));
    const d = downloads.open('w', 't', 'photo.jpg')!;
    await finished(d);
    expect(d.openUrl()).toBe('blob:test/1');
    expect(created[0].type).toBe('image/jpeg');
  });
});
