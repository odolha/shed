import {
  ChangeDetectionStrategy,
  Component,
  ElementRef,
  afterNextRender,
  computed,
  input,
  model,
  output,
  viewChild,
} from '@angular/core';
import { TPipe, t } from '../../i18n/i18n';
import { Icon } from '../../ui/icon';
import { Tooltip } from '../../ui/tooltip';

/** `3 of 12`, `No matches`; nothing while the field is empty. */
export function findCount(query: string, current: number, count: number): string {
  if (!query.trim()) return '';
  if (!count) return t('ai.find.none');
  if (current < 0) return t('ai.find.total', { n: count });
  return t('ai.find.count', { at: current + 1, n: count });
}

/** Find in the conversation: the field, how many, previous and next, case, close. */
@Component({
  selector: 'shed-ai-find-bar',
  changeDetection: ChangeDetectionStrategy.OnPush,
  imports: [TPipe, Icon, Tooltip],
  template: `
    <shed-icon name="search" [size]="15" class="lead" />
    <input
      #field
      class="field"
      type="text"
      spellcheck="false"
      autocomplete="off"
      [placeholder]="'ai.find.placeholder' | t"
      [attr.aria-label]="'ai.find.placeholder' | t"
      [value]="query()"
      (input)="query.set(field.value)"
      (keydown)="onKey($event)"
    />
    <span class="count small" [class.none]="!!query() && !count()" aria-live="polite">{{
      countText()
    }}</span>
    <button
      class="icon-btn small case"
      [class.on]="caseSensitive()"
      (click)="caseSensitive.set(!caseSensitive())"
      [attr.aria-pressed]="caseSensitive()"
      [shedTip]="'ai.find.case' | t"
    >
      Aa
    </button>
    <button
      class="icon-btn small"
      (click)="step.emit(-1)"
      [disabled]="!count()"
      [shedTip]="'ai.find.previous' | t"
    >
      <shed-icon name="chevron-up" />
    </button>
    <button
      class="icon-btn small"
      (click)="step.emit(1)"
      [disabled]="!count()"
      [shedTip]="'ai.find.next' | t"
    >
      <shed-icon name="chevron-down" />
    </button>
    <button class="icon-btn small" (click)="closed.emit()" [shedTip]="'ai.find.close' | t">
      <shed-icon name="close" />
    </button>
  `,
  host: { role: 'search' },
  styles: `
    :host {
      display: flex;
      align-items: center;
      gap: 4px;
      padding: 4px 8px 4px 12px;
      border-bottom: 1px solid var(--divider);
      background: var(--surface);
    }
    .lead {
      color: var(--text-dim);
    }
    .field {
      flex: 1;
      min-width: 0;
      height: 28px;
      padding: 0 6px;
      border: 0;
      background: none;
      color: var(--text);
      font: inherit;
      outline: none;
    }
    .count {
      flex: none;
      color: var(--text-dim);
      white-space: nowrap;
      padding: 0 4px;
    }
    .count.none {
      color: var(--danger);
    }
    .case {
      font-size: 12px;
      font-weight: 600;
    }
  `,
})
export class AiFindBar {
  readonly query = model('');
  readonly caseSensitive = model(false);
  readonly count = input(0);
  /** The current match, from 0 (-1: none). */
  readonly current = input(-1);
  /** Takes the focus when it opens. */
  readonly autofocus = input(true);
  readonly step = output<1 | -1>();
  readonly closed = output<void>();

  private readonly field = viewChild.required<ElementRef<HTMLInputElement>>('field');
  protected readonly countText = computed(() =>
    findCount(this.query(), this.current(), this.count()),
  );

  constructor() {
    afterNextRender(() => {
      if (this.autofocus()) this.focus();
    });
  }

  /** Focuses the field, its text selected (Ctrl+F again while it is open). */
  focus(): void {
    const f = this.field().nativeElement;
    f.focus();
    f.select();
  }

  protected onKey(e: KeyboardEvent): void {
    switch (e.key) {
      case 'Enter':
        e.preventDefault();
        this.step.emit(e.shiftKey ? -1 : 1);
        break;
      case 'ArrowDown':
        e.preventDefault();
        this.step.emit(1);
        break;
      case 'ArrowUp':
        e.preventDefault();
        this.step.emit(-1);
        break;
      case 'Escape':
        e.preventDefault();
        e.stopPropagation();
        this.closed.emit();
        break;
    }
  }
}
