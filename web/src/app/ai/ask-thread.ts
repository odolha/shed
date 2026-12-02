import { ChangeDetectionStrategy, Component, inject, input, output, signal } from '@angular/core';
import type { AskTurn } from '../../api/gen/api';
import { errorText, isFailure } from '../../api/errors';
import { WorkspacesStore } from '../../api/workspaces.store';
import { t, TPipe } from '../../i18n/i18n';
import { Dialogs } from '../../ui/dialog';
import { Icon } from '../../ui/icon';
import { MarkdownDirective } from './markdown';

/**
 * Ask, in the review: a side conversation about one change's file (`about`,
 * a change's key) or all the changes (`null`). A copy of the session on the
 * workspace answers (read-only, not saved); the thread is kept there.
 */
@Component({
  selector: 'shed-ask-thread',
  changeDetection: ChangeDetectionStrategy.OnPush,
  imports: [TPipe, Icon, MarkdownDirective],
  template: `
    <div class="ask card">
      <header class="row">
        <shed-icon name="ai" [size]="14" />
        <span class="grow ellipsis">{{ 'ai.ask.about' | t: { what: label() } }}</span>
        @if (turns().length && canChange() && !pending()) {
          <button class="btn ghost small danger" (click)="clear()">
            <shed-icon name="trash" [size]="14" />{{ 'ai.ask.clear' | t }}
          </button>
        }
        <button class="icon-btn small" (click)="closed.emit()" [attr.aria-label]="'common.close' | t">
          <shed-icon name="close" [size]="14" />
        </button>
      </header>
      @if (!turns().length && !pending()) {
        <p class="dim small">{{ 'ai.ask.intro' | t }}</p>
      }
      @for (turn of turns(); track $index) {
        <div class="q">{{ turn.question }}</div>
        <div class="a" [shedMarkdown]="turn.answer"></div>
      }
      @if (pending(); as q) {
        <div class="q">{{ q }}</div>
        <div class="a dim">{{ 'ai.ask.thinking' | t }}</div>
      }
      @if (error(); as e) {
        <div class="error-box small">{{ e }}</div>
      }
      @if (canChange()) {
        <form class="row" (submit)="$event.preventDefault(); ask()">
          <input
            class="grow"
            type="text"
            [value]="text()"
            (input)="text.set($any($event.target).value)"
            [placeholder]="'ai.ask.placeholder' | t"
            [attr.aria-label]="'ai.ask.placeholder' | t"
            [disabled]="!!pending()"
          />
          <button class="btn small" type="submit" [disabled]="!!pending() || !text().trim()">
            <shed-icon name="send" [size]="14" />{{ 'ai.ask.ask' | t }}
          </button>
        </form>
      }
    </div>
  `,
  styles: `
    .ask {
      margin: 6px 4px 8px;
      padding: 8px 10px;
      border-left: 3px solid var(--accent);
      display: flex;
      flex-direction: column;
      gap: 6px;
    }
    .row {
      display: flex;
      align-items: center;
      gap: 6px;
    }
    .q {
      align-self: flex-end;
      max-width: 90%;
      padding: 4px 8px;
      border-radius: 6px;
      background: var(--hover);
      white-space: pre-wrap;
    }
    .a {
      overflow-x: auto;
    }
    input {
      min-width: 0;
    }
  `,
})
export class AskThread {
  readonly workspace = input.required<string>();
  readonly tab = input.required<string>();
  /** A change's key (a question about its file), or `null` (all the changes). */
  readonly about = input<string | null>(null);
  readonly label = input('');
  readonly turns = input<AskTurn[]>([]);
  readonly canChange = input(false);
  /** A question was answered: kept on the workspace too. */
  readonly asked = output<AskTurn>();
  readonly cleared = output<void>();
  readonly closed = output<void>();

  private readonly store = inject(WorkspacesStore);
  private readonly dialogs = inject(Dialogs);
  protected readonly text = signal('');
  protected readonly pending = signal<string | null>(null);
  protected readonly error = signal<string | null>(null);

  async ask(): Promise<void> {
    const question = this.text().trim();
    if (!question || this.pending()) return;
    this.pending.set(question);
    this.error.set(null);
    this.text.set('');
    try {
      const answer = await this.store.call(
        this.workspace(),
        { type: 'AiAsk', content: { tab: this.tab(), about: this.about(), question } },
        'Text',
        300_000,
      );
      this.asked.emit({ question, answer });
    } catch (e) {
      this.error.set(isFailure(e, 'unsupported') ? t('ai.ask.unsupported') : errorText(e));
      this.text.set(question);
    } finally {
      this.pending.set(null);
    }
  }

  protected async clear(): Promise<void> {
    const ok = await this.dialogs.confirm({ title: t('ai.ask.clearTitle'), body: t('ai.ask.clearBody'), ok: t('ai.ask.clearOk'), danger: true });
    if (!ok) return;
    try {
      await this.store.call(this.workspace(), { type: 'AiForgetAsked', content: { tab: this.tab(), about: this.about() } }, 'Done');
      this.cleared.emit();
    } catch (e) {
      this.error.set(errorText(e));
    }
  }
}
