import { NgTemplateOutlet } from '@angular/common';
import { ChangeDetectionStrategy, Component, computed, effect, inject, input, output, signal } from '@angular/core';
import type { AskTurn, Review, ReviewChange, ReviewRepo } from '../../api/gen/api';
import { errorText, isFailure } from '../../api/errors';
import { WorkspacesStore } from '../../api/workspaces.store';
import { TPipe } from '../../i18n/i18n';
import { Icon } from '../../ui/icon';
import { Menu, MenuTrigger } from '../../ui/menu';
import { Notices } from '../../ui/notices';
import { DiffView } from '../shared/diff-view';
import { tildify } from '../shared/tabs';
import { AskThread } from './ask-thread';

/**
 * What Claude changed, for review: each change with Viewed, Why and its
 * diff; Ask opens a side conversation about a change's file, or about all.
 * Files that changed meanwhile, not by the session, are a group of their
 * own under each repository, closed at first and not counted.
 */
@Component({
  selector: 'shed-ai-review',
  changeDetection: ChangeDetectionStrategy.OnPush,
  imports: [NgTemplateOutlet, TPipe, Icon, Menu, MenuTrigger, DiffView, AskThread],
  template: `
    <header class="head">
      <h2 class="grow">{{ 'ai.review.title' | t }}</h2>
      @if (all().length) {
        <span class="dim small">{{ 'ai.review.viewed' | t: { n: viewedCount(), of: all().length } }}</span>
        @if (canChange()) {
          <button class="btn small" [disabled]="explaining()" (click)="explain(keys())">
            <shed-icon name="ai" />{{ 'ai.review.explainAll' | t }}
          </button>
        }
        @if (canChange() || review()?.thread?.length) {
          <button class="btn small" [class.on]="asking() === ALL" (click)="toggleAsk(ALL)">
            <shed-icon name="question" />{{ 'ai.ask.all' | t }}
            @if (review()?.thread?.length; as n) {
              <span class="chip accent">{{ n }}</span>
            }
          </button>
        }
      }
      <button class="icon-btn" (click)="load()" [attr.aria-label]="'common.refresh' | t"><shed-icon name="refresh" /></button>
      @if (review()?.repos?.length) {
        <button class="icon-btn" [shedMenu]="more" [attr.aria-label]="'common.more' | t"><shed-icon name="more" /></button>
        <shed-menu #more>
          <button class="menu-item" (click)="collapseAll(true)"><shed-icon name="collapse-all" />{{ 'ai.review.collapseAll' | t }}</button>
          <button class="menu-item" (click)="collapseAll(false)"><shed-icon name="expand-all" />{{ 'ai.review.expandAll' | t }}</button>
        </shed-menu>
      }
    </header>
    @if (!loading() && fallbackKey(); as note) {
      <div class="note small"><shed-icon name="alert" />{{ note | t }}</div>
    }
    <div class="body">
      @if (loading()) {
        <div class="empty">{{ 'common.loading' | t }}</div>
      } @else if (unsupported()) {
        <div class="empty">{{ 'ai.review.unsupported' | t }}</div>
      } @else if (error(); as e) {
        <div class="error-box">{{ e }}</div>
      } @else {
        @if (asking() === ALL) {
          <shed-ask-thread
            [workspace]="workspace()"
            [tab]="tab()"
            [about]="null"
            [label]="'ai.ask.allChanges' | t"
            [turns]="review()?.thread ?? []"
            [canChange]="canChange()"
            (asked)="addTurn(null, $event)"
            (cleared)="clearThread(null)"
            (closed)="asking.set(null)"
          />
        }
        @for (repo of review()?.repos ?? []; track repo.root) {
          <section class="repo" [class.closed]="isClosed(repo)">
            <h3 class="repo">
              <button class="repo-toggle" (click)="toggleRepo(repo)" [attr.aria-expanded]="!isClosed(repo)">
                <shed-icon [name]="isClosed(repo) ? 'chevron-right' : 'chevron-down'" />
                <span class="name">{{ name(repo) }}</span>
                <span class="mono small dim ellipsis">{{ tilde(repo.root) }}</span>
              </button>
              @if (repo.outside) {
                <span class="chip" [class.warn]="!fenced()" [class.danger]="fenced()">{{ (fenced() ? 'ai.review.outsideFence' : 'ai.review.outside') | t }}</span>
              }
              @if (repo.plain) {
                <span class="chip">{{ 'ai.review.notGit' | t }}</span>
              }
              @let n = counts(repo);
              <span class="counts small">
                @if (n.added) {
                  <span class="added">+{{ n.added }}</span>
                }
                @if (n.removed) {
                  <span class="removed">−{{ n.removed }}</span>
                }
                <span class="dim" [class.all]="n.viewed === n.changes">{{ 'ai.review.viewed' | t: { n: n.viewed, of: n.changes } }}</span>
              </span>
            </h3>
            @if (!isClosed(repo)) {
              @for (c of own(repo); track c.key) {
                <ng-container *ngTemplateOutlet="change; context: { $implicit: c }" />
              }
              @if (meanwhile(repo); as others) {
                @if (others.length) {
                  <div class="meanwhile">
                    <button class="meanwhile-toggle small" (click)="toggleMeanwhile(repo)" [attr.aria-expanded]="isMeanwhileOpen(repo)">
                      <shed-icon [name]="isMeanwhileOpen(repo) ? 'chevron-down' : 'chevron-right'" />
                      <span class="grow">{{ (review()?.commands ? 'ai.review.meanwhileCommand' : 'ai.review.meanwhile') | t }}</span>
                      <span class="dim">{{ others.length }}</span>
                    </button>
                    @if (isMeanwhileOpen(repo)) {
                      @for (c of others; track c.key) {
                        <ng-container *ngTemplateOutlet="change; context: { $implicit: c }" />
                      }
                    }
                  </div>
                }
              }
            }
          </section>
        } @empty {
          <div class="empty">{{ 'ai.review.none' | t }}</div>
        }
      }
    </div>
    <ng-template #change let-c>
      <article class="change card" [class.viewed]="c.viewed">
        <header class="row">
          <button class="icon-btn small" (click)="toggle(c.key)" [attr.aria-expanded]="isOpen(c)">
            <shed-icon [name]="isOpen(c) ? 'chevron-down' : 'chevron-right'" />
          </button>
          <span class="status mono" [attr.data-s]="c.status">{{ c.status }}</span>
          <span class="mono ellipsis grow">{{ c.path }}</span>
          <span class="chip">{{ layerName(c.layer) | t }}</span>
          @if (canChange()) {
            <button class="btn ghost small" [disabled]="explaining()" (click)="explain([c.key])">
              {{ 'ai.review.explain' | t }}
            </button>
          }
          @if (canChange() || c.thread?.length) {
            <button class="btn ghost small" [class.on]="asking() === c.key" (click)="toggleAsk(c.key)">
              {{ 'ai.ask.ask' | t }}
              @if (c.thread?.length; as n) {
                <span class="chip accent">{{ n }}</span>
              }
            </button>
          }
          <label class="check small">
            <input type="checkbox" [checked]="c.viewed" [disabled]="!canChange()" (change)="setViewed(c, !c.viewed)" />
            {{ 'ai.review.viewedBox' | t }}
          </label>
        </header>
        @if (c.explanation) {
          <div class="why"><strong>{{ 'ai.review.why' | t }}</strong> {{ c.explanation }}</div>
        }
        @if (asking() === c.key) {
          <shed-ask-thread
            [workspace]="workspace()"
            [tab]="tab()"
            [about]="c.key"
            [label]="c.path"
            [turns]="c.thread ?? []"
            [canChange]="canChange()"
            (asked)="addTurn(c, $event)"
            (cleared)="clearThread(c)"
            (closed)="asking.set(null)"
          />
        }
        @if (isOpen(c)) {
          <shed-diff [diff]="c.diff" />
        }
      </article>
    </ng-template>
  `,
  styles: `
    :host {
      display: flex;
      flex-direction: column;
      min-height: 0;
      flex: 1;
    }
    .head {
      display: flex;
      align-items: center;
      gap: 8px;
      flex-wrap: wrap;
      padding: 8px 12px;
      border-bottom: 1px solid var(--divider);
    }
    .body {
      flex: 1;
      overflow: auto;
      padding: 12px;
    }
    section {
      margin-bottom: 16px;
    }
    h3 {
      margin: 0 0 6px;
    }
    h3.repo {
      display: flex;
      align-items: center;
      flex-wrap: wrap;
      gap: 6px;
      font-weight: normal;
    }
    .repo-toggle {
      display: flex;
      align-items: center;
      gap: 6px;
      min-width: 0;
      max-width: 100%;
      padding: 2px 4px;
      border: 0;
      border-radius: 4px;
      background: none;
      color: inherit;
      font: inherit;
      cursor: pointer;
    }
    .repo-toggle:hover {
      background: var(--hover);
    }
    .repo-toggle .name {
      font-weight: 600;
    }
    .counts {
      display: flex;
      gap: 6px;
      margin-left: auto;
    }
    .counts .added {
      color: var(--ok);
    }
    .counts .removed {
      color: var(--danger);
    }
    .counts .all {
      color: var(--accent);
    }
    section.closed {
      margin-bottom: 4px;
    }
    .chip.warn {
      color: var(--warn);
    }
    .change {
      margin-bottom: 8px;
      padding: 6px 8px;
    }
    .change.viewed > header .mono {
      color: var(--text-dim);
    }
    .change header {
      flex-wrap: wrap;
      gap: 6px;
    }
    .status {
      width: 1.4em;
      text-align: center;
      font-weight: 600;
      color: var(--warn);
    }
    .status[data-s='A'],
    .status[data-s='?'] {
      color: var(--ok);
    }
    .status[data-s='D'] {
      color: var(--danger);
    }
    .why {
      margin: 6px 4px 8px;
      padding: 8px 10px;
      border-left: 3px solid var(--accent);
      background: var(--hover);
      border-radius: 4px;
    }
    shed-diff {
      margin-top: 6px;
    }
    .note {
      display: flex;
      align-items: center;
      gap: 6px;
      padding: 6px 12px;
      border-bottom: 1px solid var(--divider);
      color: var(--text-dim);
    }
    .meanwhile {
      margin: 4px 0 8px;
    }
    .meanwhile-toggle {
      display: flex;
      align-items: center;
      gap: 6px;
      width: 100%;
      padding: 4px;
      border: 0;
      border-radius: 4px;
      background: none;
      color: var(--text-dim);
      font: inherit;
      font-style: italic;
      cursor: pointer;
      text-align: left;
    }
    .meanwhile-toggle:hover {
      background: var(--hover);
    }
  `,
})
export class AiReviewView {
  readonly workspace = input.required<string>();
  readonly tab = input.required<string>();
  readonly home = input('');
  readonly canChange = input(false);
  /** The tab is fenced: a change outside its folders came through a grant, or past the fence. */
  readonly fenced = input(false);
  /** How many changes there are, each time the review is read. */
  readonly count = output<number>();

  private readonly store = inject(WorkspacesStore);
  private readonly notices = inject(Notices);
  protected readonly review = signal<Review | null>(null);
  protected readonly loading = signal(false);
  protected readonly error = signal<string | null>(null);
  protected readonly unsupported = signal(false);
  protected readonly explaining = signal(false);
  protected readonly ALL = '';
  /** The side conversation open: a change's key, `ALL`, or none. */
  protected readonly asking = signal<string | null>(null);
  private readonly opened = signal<Map<string, boolean>>(new Map());
  /** Repositories closed (by root): remembered for the browser tab's session. */
  protected readonly closed = signal<Set<string>>(new Set());
  /** Repositories whose changes made meanwhile are shown (closed at first). */
  protected readonly meanwhileOpen = signal<Set<string>>(new Set());

  /** The session's own changes (not those made meanwhile). */
  protected readonly all = computed<ReviewChange[]>(() => (this.review()?.repos ?? []).flatMap((r) => this.own(r)));
  protected readonly keys = computed(() => this.all().map((c) => c.key));
  protected readonly viewedCount = computed(() => this.all().filter((c) => c.viewed).length);

  constructor() {
    effect(() => {
      this.workspace();
      this.tab();
      this.closed.set(readClosed(this.closedKey()));
      void this.load();
    });
  }

  private closedKey(): string {
    return `shed.review.closed:${this.workspace()}:${this.tab()}`;
  }

  /** A repository's (or folder's) name: the last part of its path. */
  protected name(repo: ReviewRepo): string {
    return repo.root.replace(/\/+$/, '').split('/').pop() || repo.root;
  }

  /** A repository's changes made by the session… */
  protected own(repo: ReviewRepo): ReviewChange[] {
    return repo.changes.filter((c) => !c.meanwhile);
  }

  /** …and those made meanwhile, not by it. */
  protected meanwhile(repo: ReviewRepo): ReviewChange[] {
    return repo.changes.filter((c) => c.meanwhile);
  }

  protected isMeanwhileOpen(repo: ReviewRepo): boolean {
    return this.meanwhileOpen().has(repo.root);
  }

  protected toggleMeanwhile(repo: ReviewRepo): void {
    const next = new Set(this.meanwhileOpen());
    if (!next.delete(repo.root)) next.add(repo.root);
    this.meanwhileOpen.set(next);
  }

  /** Why only the files Claude edited are shown, when they are: a key to translate. */
  protected fallbackKey(): string | null {
    switch (this.review()?.fallback) {
      case 'older':
        return 'ai.review.fallbackOlder';
      case 'missing':
        return 'ai.review.fallbackMissing';
      case 'pending':
        return 'ai.review.fallbackPending';
      default:
        return null;
    }
  }

  protected isClosed(repo: ReviewRepo): boolean {
    return this.closed().has(repo.root);
  }

  protected toggleRepo(repo: ReviewRepo): void {
    const next = new Set(this.closed());
    if (!next.delete(repo.root)) next.add(repo.root);
    this.setClosed(next);
  }

  /** Collapse All (every repository closed) or Expand All. */
  protected collapseAll(close: boolean): void {
    this.setClosed(close ? new Set((this.review()?.repos ?? []).map((r) => r.root)) : new Set());
  }

  private setClosed(closed: Set<string>): void {
    this.closed.set(closed);
    try {
      sessionStorage.setItem(this.closedKey(), JSON.stringify([...closed]));
    } catch {
      // (Storage off: remembered while the view lives.)
    }
  }

  /** A repository's changes, lines added and removed, and how many are viewed. */
  protected counts(repo: ReviewRepo): { changes: number; added: number; removed: number; viewed: number } {
    let added = 0;
    let removed = 0;
    const own = this.own(repo);
    for (const c of repo.plain ? [] : own) {
      for (const h of c.diff.hunks) {
        for (const l of h.lines) {
          if (l.kind === 'added') added++;
          else if (l.kind === 'removed') removed++;
        }
      }
    }
    return { changes: own.length, added, removed, viewed: own.filter((c) => c.viewed).length };
  }

  protected tilde(p: string): string {
    return tildify(p, this.home());
  }

  /** How far a change went, as a key to translate (a commit's hash as it is). */
  protected layerName(layer: string): string {
    switch (layer) {
      case 'uncommitted':
        return 'ai.review.uncommitted';
      case 'staged':
        return 'ai.review.staged';
      case 'file':
        return 'ai.review.asItIs';
      default:
        return layer.slice(0, 8);
    }
  }

  protected toggleAsk(about: string): void {
    this.asking.set(this.asking() === about ? null : about);
  }

  /** A question answered: into the thread of the change's file (each of its layers), or all. */
  protected addTurn(c: ReviewChange | null, turn: AskTurn): void {
    this.editThreads(c, (thread) => [...thread, turn]);
  }

  protected clearThread(c: ReviewChange | null): void {
    this.editThreads(c, () => []);
  }

  private editThreads(c: ReviewChange | null, edit: (thread: AskTurn[]) => AskTurn[]): void {
    const r = this.review();
    if (!r) return;
    if (!c) {
      this.review.set({ ...r, thread: edit(r.thread ?? []) });
      return;
    }
    const root = r.repos.find((repo) => repo.changes.some((x) => x.key === c.key))?.root;
    const same = (repo: ReviewRepo, x: ReviewChange) => repo.root === root && x.path === c.path;
    this.review.set({
      ...r,
      repos: r.repos.map((repo) => ({ ...repo, changes: repo.changes.map((x) => (same(repo, x) ? { ...x, thread: edit(x.thread ?? []) } : x)) })),
    });
  }

  protected isOpen(c: ReviewChange): boolean {
    // Changes not viewed yet are open, viewed ones folded, unless toggled.
    return this.opened().get(c.key) ?? !c.viewed;
  }

  protected toggle(key: string): void {
    const c = (this.review()?.repos ?? []).flatMap((r) => r.changes).find((x) => x.key === key);
    if (!c) return;
    const open = this.isOpen(c);
    this.opened.update((m) => new Map(m).set(key, !open));
  }

  async load(): Promise<void> {
    this.loading.set(true);
    this.error.set(null);
    this.unsupported.set(false);
    try {
      const review = await this.store.call(this.workspace(), { type: 'AiReview', content: { tab: this.tab() } }, 'Review', 60_000);
      this.review.set(review);
      this.count.emit(review.repos.reduce((n, r) => n + this.own(r).length, 0));
    } catch (e) {
      if (isFailure(e, 'unsupported')) this.unsupported.set(true);
      else this.error.set(errorText(e));
    } finally {
      this.loading.set(false);
    }
  }

  protected async setViewed(c: ReviewChange, viewed: boolean): Promise<void> {
    this.patch(c.key, { viewed });
    const r = await this.notices.run(
      this.store.request(this.workspace(), { type: 'AiSetViewed', content: { tab: this.tab(), key: c.key, viewed } }),
    );
    if (r === undefined) this.patch(c.key, { viewed: !viewed });
  }

  protected async explain(keys: string[]): Promise<void> {
    if (!keys.length) return;
    this.explaining.set(true);
    try {
      const list = await this.notices.run(
        this.store.call(this.workspace(), { type: 'AiExplain', content: { tab: this.tab(), keys } }, 'Explained', 180_000),
      );
      for (const x of list ?? []) this.patch(x.key, { explanation: x.text });
    } finally {
      this.explaining.set(false);
    }
  }

  private patch(key: string, change: Partial<ReviewChange>): void {
    const r = this.review();
    if (!r) return;
    this.review.set({
      ...r,
      repos: r.repos.map((repo) => ({
        ...repo,
        changes: repo.changes.map((c) => (c.key === key ? { ...c, ...change } : c)),
      })),
    });
  }
}

/** The repositories closed in a tab's review, as this browser tab remembers them. */
function readClosed(key: string): Set<string> {
  try {
    const kept: unknown = JSON.parse(sessionStorage.getItem(key) ?? '[]');
    return new Set(Array.isArray(kept) ? kept.filter((k): k is string => typeof k === 'string') : []);
  } catch {
    return new Set();
  }
}
