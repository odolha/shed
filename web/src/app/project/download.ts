/**
 * Downloading a project's files, whatever they are: the workspace gives a
 * file's bytes in pieces (`ReadFileBytes`, at most `MAX_FILE_CHUNK` each,
 * files up to `MAX_DOWNLOAD`), asked for one after another, so a big file
 * never sits in one frame and the next piece is asked for only when the last
 * is written (the throttle).
 *
 * Where the pieces go: straight to a file on disk where the browser lets us
 * pick one (`showSaveFilePicker`, Chrome and Edge: nothing held in memory),
 * else into a Blob saved through a temporary `a[download]`. Open (a new tab
 * on a Blob URL) is only for kinds browsers show without running anything
 * (`openableType`, by the file's name, never the workspace's say): a blob:
 * URL has this page's origin, so HTML, SVG or XML there could run as us.
 */

import { Injectable, type Signal, type WritableSignal, inject, signal } from '@angular/core';
import { type Call, type FileBytes, MAX_DOWNLOAD, MAX_FILE_CHUNK } from '../../api/gen/api';
import { errorText } from '../../api/errors';
import { WorkspacesStore } from '../../api/workspaces.store';
import { t } from '../../i18n/i18n';
import { fileSize } from './highlight';

/** How long one piece may take to come. */
const PIECE_TIMEOUT = 60_000;

/** What the first piece says of the file. */
export interface FileHead {
  size: number;
  modified: number;
  mediaType: string;
}

/** The download was stopped (Cancel, or the save dialog dismissed). */
export class Cancelled extends Error {
  constructor() {
    super('cancelled');
    this.name = 'Cancelled';
  }
}

export interface FetchOptions {
  signal?: AbortSignal;
  /** Bytes per piece asked for (`MAX_FILE_CHUNK`). */
  chunk?: number;
  /** The first answer: what the file is, before any byte is written. */
  onHead?: (head: FileHead) => void | Promise<void>;
  /** After each piece is written: bytes so far, and the file's size. */
  onProgress?: (done: number, size: number) => void;
}

/**
 * Asks for a file's pieces from the start until one says `done`, writing
 * each before asking for the next. Stops (with the reason as an Error) when
 * a piece does not follow on, or the file changed meanwhile (another size
 * or last change than the first answer's); throws `Cancelled` once `signal`
 * aborts.
 */
export async function fetchPieces(
  ask: (offset: number, len: number) => Promise<FileBytes>,
  write: (bytes: Uint8Array<ArrayBuffer>) => void | Promise<void>,
  opts: FetchOptions = {},
): Promise<FileHead> {
  const chunk = opts.chunk ?? MAX_FILE_CHUNK;
  let head: FileHead | null = null;
  let offset = 0;
  for (;;) {
    if (opts.signal?.aborted) throw new Cancelled();
    const piece = await ask(offset, chunk);
    if (opts.signal?.aborted) throw new Cancelled();
    if (!head) {
      head = { size: piece.size, modified: piece.modified, mediaType: piece.mediaType };
      if (head.size > MAX_DOWNLOAD)
        throw new Error(
          t('download.tooLarge', { size: fileSize(head.size), max: fileSize(MAX_DOWNLOAD) }),
        );
      await opts.onHead?.(head);
      if (opts.signal?.aborted) throw new Cancelled();
    } else if (piece.size !== head.size || piece.modified !== head.modified) {
      throw new Error(t('download.changed'));
    }
    if (piece.offset !== offset) throw new Error(t('download.changed'));
    const bytes = fromBase64(piece.data);
    if (!bytes.length && !piece.done) throw new Error(t('download.changed'));
    if (bytes.length) await write(bytes);
    offset += bytes.length;
    opts.onProgress?.(offset, head.size);
    if (piece.done) break;
  }
  if (offset !== head.size) throw new Error(t('download.changed'));
  return head;
}

export function fromBase64(data: string): Uint8Array<ArrayBuffer> {
  const bin = atob(data);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

/** A file's name, from its path in the project. */
export function fileName(path: string): string {
  return path.split('/').filter(Boolean).pop() || 'download';
}

/**
 * The type to open a file as in a new tab, by its name, or null when it is
 * not to be opened here: PDFs, pictures (not SVG), sound, video and plain
 * text only. Never what could run in this page's origin (HTML, SVG, XML,
 * scripts).
 */
export function openableType(path: string): string | null {
  const ext = (/\.([^./]+)$/.exec(path)?.[1] ?? '').toLowerCase();
  return OPENABLE[ext] ?? null;
}

const OPENABLE: Record<string, string> = {
  pdf: 'application/pdf',
  png: 'image/png',
  jpg: 'image/jpeg',
  jpeg: 'image/jpeg',
  gif: 'image/gif',
  webp: 'image/webp',
  avif: 'image/avif',
  bmp: 'image/bmp',
  ico: 'image/x-icon',
  mp3: 'audio/mpeg',
  wav: 'audio/wav',
  ogg: 'audio/ogg',
  oga: 'audio/ogg',
  opus: 'audio/ogg',
  flac: 'audio/flac',
  m4a: 'audio/mp4',
  mp4: 'video/mp4',
  m4v: 'video/mp4',
  webm: 'video/webm',
  txt: 'text/plain',
  log: 'text/plain',
  text: 'text/plain',
};

/** Opened files are kept in memory: at most this large. */
export const MAX_OPEN = 512 * 1024 * 1024;

// ---- where the bytes go

/** A sink for a download's pieces. */
interface Sink {
  write(bytes: Uint8Array<ArrayBuffer>): Promise<void> | void;
  finish(head: FileHead): Promise<void>;
  abort(): Promise<void>;
}

interface SaveFilePicker {
  showSaveFilePicker?: (opts: { suggestedName?: string }) => Promise<FileSystemFileHandle>;
}

/** Writes to a file the user picked, piece by piece. */
function fileSink(handle: Promise<FileSystemFileHandle>): Sink {
  let writable: Promise<FileSystemWritableFileStream> | null = null;
  const open = () => (writable ??= handle.then((h) => h.createWritable()));
  return {
    async write(bytes) {
      await (await open()).write(bytes);
    },
    async finish() {
      await (await open()).close();
    },
    async abort() {
      if (writable) await (await writable).abort().catch(() => undefined);
    },
  };
}

/** Holds the pieces in memory, saved (or opened) as a Blob at the end. */
class BlobSink implements Sink {
  private parts: Uint8Array<ArrayBuffer>[] = [];
  blob: Blob | null = null;
  constructor(
    private readonly type: string | null,
    private readonly then: (blob: Blob) => void,
  ) {}
  write(bytes: Uint8Array<ArrayBuffer>): void {
    this.parts.push(bytes);
  }
  async finish(head: FileHead): Promise<void> {
    this.blob = new Blob(this.parts, {
      type: this.type ?? head.mediaType ?? 'application/octet-stream',
    });
    this.parts = [];
    this.then(this.blob);
  }
  async abort(): Promise<void> {
    this.parts = [];
  }
}

/** Saves a Blob as a file, through a link the browser downloads. */
export function saveBlob(blob: Blob, name: string): void {
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = name;
  a.rel = 'noopener';
  a.style.display = 'none';
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 60_000);
}

// ---- downloads under way

export type DownloadState = 'running' | 'done' | 'failed' | 'cancelled';

/** A download, as the downloads bar and the file view show it. */
export interface Download {
  readonly id: number;
  readonly workspace: string;
  readonly tab: string;
  readonly path: string;
  readonly name: string;
  /** Saving it, or opening it in a new tab. */
  readonly open: boolean;
  readonly done: Signal<number>;
  /** Known from the first piece. */
  readonly size: Signal<number | null>;
  readonly state: Signal<DownloadState>;
  readonly error: Signal<string | null>;
  /** Opening: the tab could not be opened by itself; a link to click instead. */
  readonly openUrl: Signal<string | null>;
  cancel(): void;
}

interface Running extends Download {
  readonly done: WritableSignal<number>;
  readonly size: WritableSignal<number | null>;
  readonly state: WritableSignal<DownloadState>;
  readonly error: WritableSignal<string | null>;
  readonly openUrl: WritableSignal<string | null>;
  readonly abort: AbortController;
}

/** How long a finished download stays in the bar. */
const SHOWN_DONE = 4000;
/** An opened file's Blob URL is let go of this long after its tab closed, or at the latest. */
const OPEN_KEPT = 60 * 60_000;

/**
 * The downloads under way (and failed ones, until dismissed). `save` and
 * `open` must be called straight from a click: the save dialog and a new tab
 * need the user's gesture, so both happen before anything is awaited.
 */
@Injectable({ providedIn: 'root' })
export class Downloads {
  readonly list = signal<Download[]>([]);
  private readonly store = inject(WorkspacesStore);
  private next = 1;

  /** Saves a file of the project: to a file picked where the browser can, else as a Blob. */
  save(workspace: string, tab: string, path: string): Download {
    const name = fileName(path);
    const picker = (window as unknown as SaveFilePicker).showSaveFilePicker;
    let sink: Sink;
    let picked: Promise<FileSystemFileHandle> | null = null;
    if (picker) {
      // Asked for at once, in the click's gesture.
      picked = picker.call(window, { suggestedName: name });
      sink = fileSink(picked);
    } else {
      sink = new BlobSink(null, (blob) => saveBlob(blob, name));
    }
    const d = this.add(workspace, tab, path, name, false);
    void this.run(d, sink, picked);
    return d;
  }

  /**
   * Opens a file in a new tab (only kinds `openableType` names): the tab is
   * opened at once, in the gesture, and shown the file once it is here. If
   * the browser blocked it, the download offers a link to click instead.
   */
  open(workspace: string, tab: string, path: string): Download | null {
    const type = openableType(path);
    if (!type) return null;
    const name = fileName(path);
    let win: Window | null = null;
    try {
      win = window.open('', '_blank');
    } catch {
      win = null;
    }
    if (win) {
      try {
        win.document.title = name;
        win.document.body.textContent = t('download.opening', { name });
        win.opener = null;
      } catch {
        // Not ours to write in: it will just be blank until the file comes.
      }
    }
    const d = this.add(workspace, tab, path, name, true);
    const sink = new BlobSink(type, (blob) => {
      const url = URL.createObjectURL(blob);
      if (win && !win.closed) {
        win.location.replace(url);
        letGoWhenClosed(win, url);
      } else {
        d.openUrl.set(url);
        setTimeout(() => URL.revokeObjectURL(url), OPEN_KEPT);
      }
    });
    void this.run(d, sink, null, MAX_OPEN).then(() => {
      if (d.state() !== 'done') win?.close();
    });
    return d;
  }

  /** The latest download of this file, if any. */
  of(workspace: string, tab: string, path: string): Download | null {
    const all = this.list();
    for (let i = all.length - 1; i >= 0; i--) {
      const d = all[i];
      if (d.workspace === workspace && d.tab === tab && d.path === path) return d;
    }
    return null;
  }

  dismiss(d: Download): void {
    if (d.state() === 'running') d.cancel();
    this.list.update((l) => l.filter((x) => x !== d));
  }

  private add(workspace: string, tab: string, path: string, name: string, open: boolean): Running {
    const abort = new AbortController();
    const d: Running = {
      id: this.next++,
      workspace,
      tab,
      path,
      name,
      open,
      done: signal(0),
      size: signal<number | null>(null),
      state: signal<DownloadState>('running'),
      error: signal<string | null>(null),
      openUrl: signal<string | null>(null),
      abort,
      cancel: () => abort.abort(),
    };
    this.list.update((l) => [...l, d]);
    return d;
  }

  private async run(
    d: Running,
    sink: Sink,
    picked: Promise<FileSystemFileHandle> | null,
    max = MAX_DOWNLOAD,
  ): Promise<void> {
    const ask = (offset: number, len: number): Promise<FileBytes> => {
      const call: Call = {
        type: 'ReadFileBytes',
        content: { tab: d.tab, path: d.path, offset, len },
      };
      return this.store.call(d.workspace, call, 'FileBytes', PIECE_TIMEOUT);
    };
    try {
      if (picked) await picked;
      const head = await fetchPieces(ask, (bytes) => sink.write(bytes), {
        signal: d.abort.signal,
        onHead: (h) => {
          d.size.set(h.size);
          if (h.size > max) throw new Error(t('download.tooLargeToOpen', { max: fileSize(max) }));
        },
        onProgress: (done) => d.done.set(done),
      });
      await sink.finish(head);
      d.state.set('done');
      if (!d.openUrl())
        setTimeout(() => this.list.update((l) => l.filter((x) => x !== d)), SHOWN_DONE);
    } catch (e) {
      await sink.abort();
      // Cancelled, or the save dialog dismissed: nothing to say.
      const dismissed = e instanceof DOMException && e.name === 'AbortError';
      if (e instanceof Cancelled || dismissed || d.abort.signal.aborted) {
        d.state.set('cancelled');
        this.list.update((l) => l.filter((x) => x !== d));
      } else {
        d.state.set('failed');
        d.error.set(errorText(e));
      }
    }
  }
}

/** Lets go of an opened file's Blob URL once its tab is closed (or after a while). */
function letGoWhenClosed(win: Window, url: string): void {
  const since = Date.now();
  const timer = setInterval(() => {
    let closed = true;
    try {
      closed = win.closed;
    } catch {
      closed = true;
    }
    if (closed || Date.now() - since > OPEN_KEPT) {
      clearInterval(timer);
      URL.revokeObjectURL(url);
    }
  }, 5000);
}
