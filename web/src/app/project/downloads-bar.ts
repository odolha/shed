/**
 * Downloads under way, at the bottom of the screen: each with its progress
 * and Cancel; a failed one says why until dismissed; an opened file whose
 * tab the browser blocked offers a link to open it.
 */

import { ChangeDetectionStrategy, Component, inject } from '@angular/core';
import { TPipe, t } from '../../i18n/i18n';
import { Icon } from '../../ui/icon';
import { type Download, Downloads } from './download';
import { fileSize } from './highlight';

@Component({
  selector: 'shed-downloads',
  changeDetection: ChangeDetectionStrategy.OnPush,
  imports: [Icon, TPipe],
  template: `
    @if (downloads.list().length) {
      <div class="stack" role="status" aria-live="polite" [attr.aria-label]="'download.list' | t">
        @for (d of downloads.list(); track d.id) {
          <div class="item" [class.failed]="d.state() === 'failed'">
            <shed-icon [name]="d.open ? 'external' : 'download'" [size]="16" />
            <div class="grow main">
              <span class="name ellipsis" [title]="d.path">{{ d.name }}</span>
              @if (d.error(); as e) {
                <span class="error small">{{ e }}</span>
              } @else if (d.openUrl(); as url) {
                <a class="small" [href]="url" target="_blank" rel="noopener">{{
                  'download.openLink' | t: { name: d.name }
                }}</a>
              } @else if (d.state() === 'done') {
                <span class="dim small">{{
                  (d.open ? 'download.opened' : 'download.done') | t
                }}</span>
              } @else {
                <div
                  class="bar"
                  role="progressbar"
                  aria-valuemin="0"
                  [attr.aria-valuemax]="d.size() ?? 0"
                  [attr.aria-valuenow]="d.done()"
                >
                  <div class="fill" [style.width.%]="percent(d)"></div>
                </div>
                <span class="dim small">{{ progress(d) }}</span>
              }
            </div>
            @if (d.state() === 'running') {
              <button class="btn small ghost" (click)="d.cancel()">
                {{ 'common.cancel' | t }}
              </button>
            } @else {
              <button
                class="icon-btn small"
                (click)="downloads.dismiss(d)"
                [attr.aria-label]="'common.dismiss' | t"
              >
                <shed-icon name="close" [size]="14" />
              </button>
            }
          </div>
        }
      </div>
    }
  `,
  styles: `
    .stack {
      position: fixed;
      right: 16px;
      bottom: calc(16px + env(safe-area-inset-bottom));
      z-index: 49;
      display: flex;
      flex-direction: column;
      gap: 8px;
      width: min(360px, calc(100vw - 24px));
    }
    @media (max-width: 640px) {
      .stack {
        right: 12px;
        bottom: calc(72px + env(safe-area-inset-bottom));
      }
    }
    .item {
      display: flex;
      align-items: center;
      gap: 8px;
      padding: 8px 8px 8px 12px;
      border: 1px solid var(--divider);
      border-radius: var(--radius);
      background: var(--raised);
      box-shadow: var(--shadow);
    }
    .item > shed-icon {
      color: var(--accent);
      flex: none;
    }
    .item.failed {
      border-color: color-mix(in srgb, var(--danger) 55%, var(--divider));
    }
    .main {
      display: flex;
      flex-direction: column;
      gap: 3px;
      min-width: 0;
    }
    .name {
      font-family: var(--mono);
      font-size: 12.5px;
    }
    .error {
      color: var(--danger);
    }
    .bar {
      height: 4px;
      border-radius: 2px;
      background: var(--hover);
      overflow: hidden;
    }
    .fill {
      height: 100%;
      background: var(--accent);
    }
  `,
})
export class DownloadsBar {
  protected readonly downloads = inject(Downloads);

  protected percent(d: Download): number {
    return downloadPercent(d);
  }

  protected progress(d: Download): string {
    return downloadProgress(d);
  }
}

export function downloadPercent(d: Download): number {
  const size = d.size();
  if (!size) return d.state() === 'done' ? 100 : 0;
  return Math.min(100, (d.done() / size) * 100);
}

export function downloadProgress(d: Download): string {
  const size = d.size();
  if (size === null) return t('download.starting');
  return t('download.progress', { done: fileSize(d.done()), size: fileSize(size) });
}
