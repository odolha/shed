/**
 * A Markdown file's View: its blocks (`md-doc.ts`) as elements made by the
 * template, never HTML set from the file. Pictures of the project are read
 * with `ReadFile`; diagrams and math come drawn from the workspace
 * (`RenderMarkdownPicture`, in this theme's colours, at this width and the
 * screen's scale); code blocks are coloured by the workspace too
 * (`HighlightCode`). What comes back is kept for the session.
 */

import { NgTemplateOutlet } from '@angular/common';
import {
  ChangeDetectionStrategy,
  Component,
  DestroyRef,
  ElementRef,
  computed,
  effect,
  inject,
  input,
  output,
  signal,
  untracked,
} from '@angular/core';
import type { Highlight, MarkdownPictureKind } from '../../api/gen/api';
import { WorkspacesStore } from '../../api/workspaces.store';
import { errorText } from '../../api/errors';
import { TPipe, t } from '../../i18n/i18n';
import { Clipboard } from '../../ui/clipboard';
import { Icon } from '../../ui/icon';
import { pictureUrl } from '../shared/diff-view';
import { type Segment, highlightLine } from './highlight';
import { type AlertKind, type MdBlock, type MdLink, type Run, codeBlocks, parseDoc } from './md-doc';

/** Where a link to another file of the project goes. */
export interface MdOpen {
  path: string;
  anchor: string | null;
}

type Drawn = { url: string; width: number; height: number } | { error: string };
type Pic = { url: string } | { error: string } | { loading: true };

/** Drawings and code colours, by what they are made from (for the session, the newest kept). */
const drawings = new Map<string, Drawn>();
const colours = new Map<string, Highlight[][]>();
const KEPT = 300;

function keep<V>(map: Map<string, V>, key: string, value: V): void {
  map.delete(key);
  map.set(key, value);
  while (map.size > KEPT) map.delete(map.keys().next().value!);
}

/** Widths in steps, as the workspace rounds them. */
function widthStep(px: number): number {
  return Math.min(2048, Math.max(160, Math.ceil(px / 160) * 160));
}

const ALERT_ICON: Record<AlertKind, string> = { note: 'question', tip: 'check', important: 'bookmark', warning: 'warning', caution: 'alert' };

@Component({
  selector: 'shed-md-view',
  changeDetection: ChangeDetectionStrategy.OnPush,
  imports: [NgTemplateOutlet, Icon, TPipe],
  template: `
    <article class="doc" [attr.aria-label]="path()">
      <ng-container *ngTemplateOutlet="blocksT; context: { $implicit: blocks() }" />
    </article>

    <ng-template #blocksT let-blocks>
      @for (b of blocks; track $index) {
        @switch (b.t) {
          @case ('heading') {
            @switch (b.level) {
              @case (1) { <h1 [attr.data-anchor]="b.anchor"><ng-container *ngTemplateOutlet="runsT; context: { $implicit: b.runs }" /></h1> }
              @case (2) { <h2 [attr.data-anchor]="b.anchor"><ng-container *ngTemplateOutlet="runsT; context: { $implicit: b.runs }" /></h2> }
              @case (3) { <h3 [attr.data-anchor]="b.anchor"><ng-container *ngTemplateOutlet="runsT; context: { $implicit: b.runs }" /></h3> }
              @case (4) { <h4 [attr.data-anchor]="b.anchor"><ng-container *ngTemplateOutlet="runsT; context: { $implicit: b.runs }" /></h4> }
              @case (5) { <h5 [attr.data-anchor]="b.anchor"><ng-container *ngTemplateOutlet="runsT; context: { $implicit: b.runs }" /></h5> }
              @default { <h6 [attr.data-anchor]="b.anchor"><ng-container *ngTemplateOutlet="runsT; context: { $implicit: b.runs }" /></h6> }
            }
          }
          @case ('para') {
            <p><ng-container *ngTemplateOutlet="runsT; context: { $implicit: b.runs }" /></p>
          }
          @case ('list') {
            @if (b.ordered) {
              <ol [attr.start]="b.start === 1 ? null : b.start">
                <ng-container *ngTemplateOutlet="itemsT; context: { $implicit: b.items }" />
              </ol>
            } @else {
              <ul>
                <ng-container *ngTemplateOutlet="itemsT; context: { $implicit: b.items }" />
              </ul>
            }
          }
          @case ('quote') {
            @if (b.alert) {
              <div class="alert" [class]="'alert alert-' + b.alert" role="note">
                <p class="alert-title"><shed-icon [name]="alertIcon(b.alert)" [size]="15" />{{ 'md.alert.' + b.alert | t }}</p>
                <ng-container *ngTemplateOutlet="blocksT; context: { $implicit: b.blocks }" />
              </div>
            } @else {
              <blockquote><ng-container *ngTemplateOutlet="blocksT; context: { $implicit: b.blocks }" /></blockquote>
            }
          }
          @case ('code') {
            <ng-container *ngTemplateOutlet="codeT; context: { $implicit: b.code, lines: codeLines(b) }" />
          }
          @case ('table') {
            <div class="table-wrap" tabindex="0">
              <table>
                <thead>
                  <tr>
                    @for (c of b.header; track $index) {
                      <th [style.text-align]="b.align[$index]"><ng-container *ngTemplateOutlet="runsT; context: { $implicit: c }" /></th>
                    }
                  </tr>
                </thead>
                <tbody>
                  @for (row of b.rows; track $index) {
                    <tr>
                      @for (c of row; track $index) {
                        <td [style.text-align]="b.align[$index]"><ng-container *ngTemplateOutlet="runsT; context: { $implicit: c }" /></td>
                      }
                    </tr>
                  }
                </tbody>
              </table>
            </div>
          }
          @case ('rule') {
            <hr />
          }
          @case ('image') {
            @let p = picture(b.path);
            @if (p && 'url' in p) {
              <figure class="pic" [class.full]="isFull(b)">
                @if (b.link) {
                  <a [attr.href]="hrefOf(b.link)" [attr.target]="b.link.kind === 'web' ? '_blank' : null" rel="noopener noreferrer" (click)="follow($event, b.link)">
                    <img [src]="p.url" [alt]="b.alt" />
                  </a>
                } @else {
                  <button type="button" class="pic-btn" (click)="toggleFull(b)" [attr.aria-label]="'md.fullSize' | t">
                    <img [src]="p.url" [alt]="b.alt" />
                  </button>
                }
              </figure>
            } @else {
              <p class="pic-missing dim">
                <shed-icon name="image" [size]="14" />
                {{ b.alt || b.url }}@if (p && 'error' in p) { <span class="small"> ({{ p.error }})</span> }
              </p>
            }
          }
          @case ('diagram') {
            <ng-container *ngTemplateOutlet="drawT; context: { $implicit: b, src: b.source, lang: b.kind }" />
          }
          @case ('math') {
            <ng-container *ngTemplateOutlet="drawT; context: { $implicit: b, src: b.tex, lang: 'tex' }" />
          }
          @case ('footnotes') {
            <section class="footnotes" [attr.aria-label]="'md.footnotes' | t">
              <ol>
                @for (n of b.items; track n.label) {
                  <li [attr.value]="n.number" [attr.data-anchor]="n.anchor"><ng-container *ngTemplateOutlet="runsT; context: { $implicit: n.runs }" /></li>
                }
              </ol>
            </section>
          }
        }
      }
    </ng-template>

    <ng-template #itemsT let-items>
      @for (it of items; track $index) {
        <li [class.task]="it.task !== null">
          @if (it.task !== null) {
            <input type="checkbox" disabled [checked]="it.task" [attr.aria-label]="(it.task ? 'md.done' : 'md.todo') | t" />
          }
          <ng-container *ngTemplateOutlet="blocksT; context: { $implicit: it.blocks }" />
        </li>
      }
    </ng-template>

    <ng-template #runsT let-runs>
      @for (r of runs; track $index) {@if (r.br) {<br />} @else if (r.link) {<a [attr.href]="hrefOf(r.link)" [attr.target]="r.link.kind === 'web' ? '_blank' : null" rel="noopener noreferrer" [class]="runClass(r)" (click)="follow($event, r.link)">{{ r.text }}</a>} @else if (runClass(r)) {<span [class]="runClass(r)">{{ r.text }}</span>} @else {<ng-container>{{ r.text }}</ng-container>}}
    </ng-template>

    <ng-template #codeT let-code let-lines="lines">
      <div class="code-block">
        <button type="button" class="btn small ghost code-copy" (click)="copy(code)">{{ 'common.copy' | t }}</button>
        <pre tabindex="0"><code>@for (line of lines; track $index) {<span class="ln">@for (s of line; track $index) {<span [class]="s.cls ?? ''">{{ s.text }}</span>}</span>}</code></pre>
      </div>
    </ng-template>

    <ng-template #drawT let-b let-src="src" let-lang="lang">
      @let d = drawing(b);
      @if (d && 'url' in d) {
        <figure class="drawn" [class.diagram]="b.t === 'diagram'" [class.full]="isFull(b)">
          <button type="button" class="pic-btn" (click)="toggleFull(b)" [attr.aria-label]="'md.fullSize' | t">
            <img [src]="d.url" [style.width.px]="d.width" [alt]="b.t === 'math' ? src : ('md.diagram' | t)" />
          </button>
        </figure>
      } @else if (d && 'error' in d) {
        <ng-container *ngTemplateOutlet="codeT; context: { $implicit: src, lines: plainLines(src) }" />
        <p class="draw-error small" role="status">
          <shed-icon name="alert" [size]="13" />{{ (b.t === 'math' ? 'md.mathFailed' : 'md.diagramFailed') | t: { why: d.error } }}
        </p>
      } @else {
        <p class="dim small drawing">{{ (b.t === 'math' ? 'md.settingMath' : 'md.drawing') | t }}</p>
      }
    </ng-template>
  `,
  styles: `
    :host {
      display: block;
    }
    .doc {
      max-width: 920px;
      padding: 12px 18px 40px;
      font-size: 15px;
      line-height: 1.6;
      overflow-wrap: anywhere;
    }
    .doc > :first-child {
      margin-top: 0;
    }
    p,
    ul,
    ol,
    blockquote,
    .alert,
    .table-wrap,
    .code-block,
    figure {
      margin: 0 0 0.9em;
    }
    h1,
    h2,
    h3,
    h4,
    h5,
    h6 {
      margin: 1.3em 0 0.55em;
      line-height: 1.3;
      font-weight: 600;
      scroll-margin-top: 12px;
    }
    h1 {
      font-size: 1.75em;
      padding-bottom: 0.25em;
      border-bottom: 1px solid var(--divider);
    }
    h2 {
      font-size: 1.4em;
      padding-bottom: 0.2em;
      border-bottom: 1px solid var(--divider);
    }
    h3 {
      font-size: 1.2em;
    }
    h4 {
      font-size: 1.05em;
    }
    h5 {
      font-size: 0.95em;
    }
    h6 {
      font-size: 0.9em;
      color: var(--text-dim);
    }
    ul,
    ol {
      padding-left: 1.6em;
    }
    li > p,
    li > ul,
    li > ol {
      margin: 0.15em 0;
    }
    li.task {
      list-style: none;
      margin-left: -1.4em;
    }
    li.task > input {
      margin: 0 0.45em 0 0;
      vertical-align: -0.1em;
    }
    li.task > p:first-of-type {
      display: inline;
    }
    a {
      color: var(--accent);
      text-decoration: underline;
      text-underline-offset: 2px;
      cursor: pointer;
    }
    .b {
      font-weight: 650;
    }
    .i {
      font-style: italic;
    }
    .s {
      text-decoration: line-through;
    }
    .code,
    .math {
      padding: 0.05em 0.35em;
      border-radius: 4px;
      background: color-mix(in srgb, var(--text) 9%, transparent);
      font: 0.88em var(--mono);
    }
    .math {
      font-style: italic;
    }
    .sup {
      font-size: 0.75em;
      vertical-align: super;
      line-height: 0;
      text-decoration: none;
    }
    blockquote {
      padding: 0 0 0 12px;
      border-left: 3px solid var(--divider);
      color: var(--text-dim);
    }
    .alert {
      --tone: var(--info);
      padding: 6px 12px;
      border-left: 3px solid var(--tone);
      border-radius: 0 var(--radius-sm) var(--radius-sm) 0;
      background: color-mix(in srgb, var(--tone) 7%, transparent);
    }
    .alert > :last-child {
      margin-bottom: 0.3em;
    }
    .alert-title {
      display: flex;
      align-items: center;
      gap: 6px;
      margin: 0.2em 0 0.3em;
      font-weight: 600;
      color: var(--tone);
    }
    .alert-tip {
      --tone: var(--ok);
    }
    .alert-important {
      --tone: var(--ansi-5);
    }
    .alert-warning {
      --tone: var(--warn);
    }
    .alert-caution {
      --tone: var(--danger);
    }
    .table-wrap {
      max-width: 100%;
      overflow-x: auto;
    }
    table {
      border-collapse: collapse;
      font-size: 0.93em;
    }
    th,
    td {
      padding: 5px 11px;
      border: 1px solid var(--divider);
      vertical-align: top;
      min-width: 3em;
    }
    th {
      background: var(--surface);
      font-weight: 600;
    }
    tbody tr:nth-child(2n) td {
      background: color-mix(in srgb, var(--surface) 55%, transparent);
    }
    .code-block {
      position: relative;
    }
    pre {
      margin: 0;
      padding: 10px 12px;
      overflow-x: auto;
      border-radius: var(--radius-sm);
      background: var(--surface);
      border: 1px solid var(--divider);
      font: 12.5px/1.55 var(--mono);
      tab-size: 4;
    }
    .ln {
      display: block;
      min-height: 1.55em;
      white-space: pre;
    }
    .code-copy {
      position: absolute;
      top: 4px;
      right: 4px;
      opacity: 0.85;
    }
    hr {
      border: 0;
      border-top: 1px solid var(--divider);
      margin: 1.4em 0;
    }
    figure {
      max-width: 100%;
    }
    .pic-btn {
      display: block;
      max-width: 100%;
      padding: 0;
      border: 0;
      background: none;
      cursor: zoom-in;
    }
    figure img {
      display: block;
      max-width: 100%;
      height: auto;
    }
    figure.full {
      overflow-x: auto;
    }
    figure.full .pic-btn {
      max-width: none;
      cursor: zoom-out;
    }
    figure.full img {
      max-width: none;
    }
    .drawn.diagram {
      display: flex;
      justify-content: center;
      padding: 8px;
      border: 1px solid var(--divider);
      border-radius: var(--radius-sm);
    }
    .drawn.diagram.full {
      justify-content: flex-start;
    }
    .pic-missing {
      display: flex;
      align-items: center;
      gap: 6px;
    }
    .draw-error {
      display: flex;
      align-items: center;
      gap: 5px;
      margin: -0.5em 0 0.9em;
      color: var(--danger);
    }
    .footnotes {
      margin-top: 2em;
      padding-top: 0.6em;
      border-top: 1px solid var(--divider);
      font-size: 0.9em;
      color: var(--text-dim);
    }
    .footnotes li {
      scroll-margin-top: 12px;
    }
    @media (max-width: 640px) {
      .doc {
        padding: 10px 14px 32px;
        font-size: 16px;
      }
    }
  `,
})
export class MdView {
  readonly workspace = input.required<string>();
  readonly tab = input.required<string>();
  /** The file's path from the project's folder (links and pictures are relative to it). */
  readonly path = input.required<string>();
  readonly text = input.required<string>();
  /** Bumped to read the pictures again. */
  readonly changed = input(0);
  /** An anchor to show once drawn. */
  readonly anchor = input<string | null>(null);
  readonly open = output<MdOpen>();

  private readonly store = inject(WorkspacesStore);
  private readonly clipboard = inject(Clipboard);
  private readonly host = inject<ElementRef<HTMLElement>>(ElementRef);

  protected readonly blocks = computed(() => parseDoc(this.text(), this.path()));
  private readonly pictures = signal(new Map<string, Pic>());
  /** Bumped when drawings or code colours arrive (they are kept outside). */
  private readonly arrived = signal(0);
  private readonly width = signal(0);
  private readonly theme = signal(0);
  private readonly full = signal(new Set<MdBlock>());
  /** The theme's colours and the screen's scale, as drawings are asked for. */
  private readonly look = computed(() => {
    this.theme();
    const scale = Math.min(4, Math.max(1, Math.round((window.devicePixelRatio || 1) * 2) / 2));
    const style = getComputedStyle(document.documentElement);
    const hex = (name: string) => {
      const v = style.getPropertyValue(name).trim();
      return /^#[0-9a-f]{6}$/i.test(v) ? v.toLowerCase() : null;
    };
    const [text, background, accent] = [hex('--text'), hex('--bg'), hex('--accent')];
    const colors = text && background && accent ? { text, background, accent } : null;
    const dark = !window.matchMedia?.('(prefers-color-scheme: light)').matches;
    return { scale, colors, dark };
  });
  private queue: { key: string; ask: () => Promise<Drawn> }[] = [];
  private asking = 0;
  private readonly pending = new Set<string>();

  constructor() {
    // (Not in every test environment.)
    const resize =
      typeof ResizeObserver === 'undefined'
        ? null
        : new ResizeObserver((entries) => {
            const w = entries[0]?.contentRect.width ?? 0;
            // Less the document's padding.
            this.width.set(Math.max(0, Math.round(w) - 36));
          });
    if (resize) resize.observe(this.host.nativeElement);
    else this.width.set(640);
    const light = window.matchMedia?.('(prefers-color-scheme: light)');
    const onTheme = () => this.theme.update((n) => n + 1);
    light?.addEventListener('change', onTheme);
    inject(DestroyRef).onDestroy(() => {
      resize?.disconnect();
      light?.removeEventListener('change', onTheme);
      this.queue = [];
    });

    // The project's pictures, read again when asked to.
    effect(() => {
      this.changed();
      this.workspace();
      this.tab();
      untracked(() => this.pictures.set(new Map()));
    });
    effect(() => {
      const blocks = this.blocks();
      const have = this.pictures();
      const ws = this.workspace();
      const tab = this.tab();
      const wanted = new Set<string>();
      for (const b of allBlocks(blocks)) if (b.t === 'image' && b.path && !have.has(b.path)) wanted.add(b.path);
      untracked(() => {
        for (const path of wanted) void this.readPicture(ws, tab, path);
      });
    });

    // Code colours, all the missing ones in one call.
    effect(() => {
      const ws = this.workspace();
      const tab = this.tab();
      const missing = new Map<string, { lang: string; code: string }>();
      for (const c of codeBlocks(this.blocks())) {
        const key = codeKey(c.lang, c.code);
        if (c.lang && !colours.has(key) && !this.pending.has(key) && c.code.length < 256 * 1024) missing.set(key, c);
      }
      if (!missing.size) return;
      untracked(() => void this.colour(ws, tab, [...missing.values()].slice(0, 200)));
    });

    // Diagrams and math, drawn by the workspace for this width and theme.
    effect(() => {
      const blocks = this.blocks();
      const width = this.width();
      this.look();
      if (!width) return;
      untracked(() => {
        for (const b of allBlocks(blocks)) {
          if (b.t !== 'diagram' && b.t !== 'math') continue;
          const key = this.drawKey(b);
          if (!key || drawings.has(key.key) || this.pending.has(key.key)) continue;
          this.pending.add(key.key);
          this.queue.push({ key: key.key, ask: key.ask });
        }
        this.pump();
      });
    });

    // An anchor asked for, once the document is there.
    effect(() => {
      const a = this.anchor();
      this.blocks();
      if (a) setTimeout(() => this.scrollTo(a));
    });
  }

  protected alertIcon(kind: AlertKind): string {
    return ALERT_ICON[kind];
  }

  protected runClass(r: Run): string {
    let c = '';
    if (r.b) c += ' b';
    if (r.i) c += ' i';
    if (r.s) c += ' s';
    if (r.code) c += ' code';
    if (r.math) c += ' math';
    if (r.sup) c += ' sup';
    return c.trim();
  }

  protected hrefOf(link: MdLink): string {
    switch (link.kind) {
      case 'web':
        return link.href;
      case 'anchor':
        return '#' + link.anchor;
      case 'file':
        return '#';
    }
  }

  protected follow(e: Event, link: MdLink): void {
    if (link.kind === 'web') return;
    e.preventDefault();
    if (link.kind === 'anchor') this.scrollTo(link.anchor);
    else this.open.emit({ path: link.path, anchor: link.anchor });
  }

  /** Shows the heading or footnote with this anchor. */
  scrollTo(anchor: string): void {
    const all = [...this.host.nativeElement.querySelectorAll<HTMLElement>('[data-anchor]')];
    const el = all.find((e) => e.dataset['anchor'] === anchor) ?? all.find((e) => e.dataset['anchor'] === anchor.toLowerCase());
    el?.scrollIntoView?.({ block: 'start' });
  }

  protected copy(text: string): void {
    void this.clipboard.copy(text);
  }

  protected isFull(b: MdBlock): boolean {
    return this.full().has(b);
  }

  protected toggleFull(b: MdBlock): void {
    this.full.update((s) => {
      const n = new Set(s);
      if (!n.delete(b)) n.add(b);
      return n;
    });
  }

  protected picture(path: string | null): Pic | null {
    return path ? (this.pictures().get(path) ?? null) : { error: t('md.outside') };
  }

  protected codeLines(b: Extract<MdBlock, { t: 'code' }>): Segment[][] {
    this.arrived();
    const hl = colours.get(codeKey(b.lang, b.code));
    return b.code.split('\n').map((line, i) => highlightLine(line, hl?.[i]));
  }

  protected plainLines(src: string): Segment[][] {
    return src.split('\n').map((line) => highlightLine(line, undefined));
  }

  protected drawing(b: MdBlock): Drawn | null {
    this.arrived();
    const key = this.drawKey(b);
    return key ? (drawings.get(key.key) ?? null) : null;
  }

  /** What a drawing is kept by, and how to ask for it. */
  private drawKey(b: MdBlock): { key: string; ask: () => Promise<Drawn> } | null {
    if (b.t !== 'diagram' && b.t !== 'math') return null;
    const width = widthStep(this.width() || 640);
    const { scale, colors, dark } = this.look();
    const kind: MarkdownPictureKind = b.t === 'math' ? 'math' : b.kind;
    const source = b.t === 'math' ? b.tex : b.source;
    const key = [kind, width, scale, dark, colors?.text, colors?.background, colors?.accent, source].join('\u0000');
    const ws = this.workspace();
    const tab = this.tab();
    const ask = async (): Promise<Drawn> => {
      try {
        const p = await this.store.call(ws, { type: 'RenderMarkdownPicture', content: { tab, kind, source, dark, colors, width, scale } }, 'MarkdownPicture');
        return { url: pictureUrl(p.picture)!, width: p.width, height: p.height };
      } catch (e) {
        return { error: errorText(e) };
      }
    };
    return { key, ask };
  }

  /** Asks for drawings two at a time, in the document's order. */
  private pump(): void {
    while (this.asking < 2 && this.queue.length) {
      const next = this.queue.shift()!;
      this.asking++;
      void next.ask().then((drawn) => {
        this.asking--;
        this.pending.delete(next.key);
        keep(drawings, next.key, drawn);
        this.arrived.update((n) => n + 1);
        this.pump();
      });
    }
  }

  private async readPicture(ws: string, tab: string, path: string): Promise<void> {
    this.pictures.update((m) => new Map(m).set(path, { loading: true }));
    let pic: Pic;
    try {
      const f = await this.store.call(ws, { type: 'ReadFile', content: { tab, path } }, 'File');
      const url = f.kind === 'picture' ? pictureUrl(f.picture) : null;
      pic = url && /^data:image\/(png|jpeg|gif|webp|svg\+xml);base64,/.test(url) ? { url } : { error: t('md.notPicture') };
    } catch (e) {
      pic = { error: errorText(e) };
    }
    if (ws !== this.workspace() || tab !== this.tab()) return;
    this.pictures.update((m) => new Map(m).set(path, pic));
  }

  private async colour(ws: string, tab: string, blocks: { lang: string; code: string }[]): Promise<void> {
    for (const b of blocks) this.pending.add(codeKey(b.lang, b.code));
    try {
      const got = await this.store.call(ws, { type: 'HighlightCode', content: { tab, blocks } }, 'CodeHighlights');
      blocks.forEach((b, i) => keep(colours, codeKey(b.lang, b.code), got[i] ?? []));
    } catch {
      // An older workspace, or offline: the code stays plain.
      for (const b of blocks) keep(colours, codeKey(b.lang, b.code), []);
    } finally {
      for (const b of blocks) this.pending.delete(codeKey(b.lang, b.code));
      this.arrived.update((n) => n + 1);
    }
  }
}

function codeKey(lang: string, code: string): string {
  return lang + '\u0000' + code;
}

/** Every block, nested ones too. */
function* allBlocks(blocks: readonly MdBlock[]): Generator<MdBlock> {
  for (const b of blocks) {
    yield b;
    if (b.t === 'quote') yield* allBlocks(b.blocks);
    else if (b.t === 'list') for (const it of b.items) yield* allBlocks(it.blocks);
  }
}
