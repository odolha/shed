import { ChangeDetectionStrategy, Component, type Signal, computed, inject, signal } from '@angular/core';
import type { AiGrant, AiInfo, AiSettings, AiSpend, AiStoppedAgent, AiTab } from '../../api/gen/api';
import { TPipe, t } from '../../i18n/i18n';
import { DialogRef, type Dialogs } from '../../ui/dialog';
import { Icon } from '../../ui/icon';
import { tildify } from '../shared/tabs';

/** Claude Code's permission modes: its value, the menu's label key. */
export const MODES: { value: string; key: string }[] = [
  { value: 'default', key: 'ai.mode.default' },
  { value: 'acceptEdits', key: 'ai.mode.acceptEdits' },
  { value: 'auto', key: 'ai.mode.auto' },
  { value: 'plan', key: 'ai.mode.plan' },
];
export const FULL_AUTO = 'bypassPermissions';

/** One choice of the sheet: its value, its name, a line about it, whether it is the tab's. */
export interface SettingChoice {
  value: string;
  name: string;
  detail?: string;
  selected: boolean;
}

/** What the settings sheet offers, from the tab and what Claude Code says it has. */
export interface SettingsChoices {
  models: SettingChoice[];
  /** Empty when the model has no efforts to choose; the first is the model's own (`""`). */
  efforts: SettingChoice[];
  modes: SettingChoice[];
  fullAuto: boolean;
  follow: boolean;
  browser: boolean;
  folders: string[];
}

/** The sheet's choices for a tab: its model (the default when none), effort, mode, switches and folders. */
export function settingsChoices(ai: AiTab, info: AiInfo | null): SettingsChoices {
  const current = ai.model ?? '';
  const all = info?.models ?? [];
  const model = all.find((m) => m.value === current) ?? all.find((m) => m.value === '');
  const models: SettingChoice[] = all.map((m) => ({
    value: m.value,
    name: m.name,
    detail: m.description || undefined,
    selected: m === model,
  }));
  if (!models.length) models.push({ value: current, name: current || t('ai.modelDefault'), selected: true });
  const effort = ai.effort ?? '';
  const list = model?.efforts ?? [];
  const efforts: SettingChoice[] = list.length
    ? [
        { value: '', name: t('ai.effortModel'), selected: effort === '' },
        ...list.map((e) => ({ value: e, name: e, selected: e === effort })),
      ]
    : [];
  const modes: SettingChoice[] = MODES.map((m) => ({ value: m.value, name: t(m.key), selected: m.value === ai.mode }));
  // A mode this version does not know, as the workspace says it.
  if (ai.mode !== FULL_AUTO && !MODES.some((m) => m.value === ai.mode)) {
    modes.push({ value: ai.mode, name: ai.mode, selected: true });
  }
  return {
    models,
    efforts,
    modes,
    fullAuto: ai.mode === FULL_AUTO,
    follow: !!ai.follow,
    browser: !!ai.browser,
    folders: ai.addDirs ?? [],
  };
}

/** The percentages a spending stop offers (0: off). */
export const STOP_AT = [0, 50, 70, 80, 90, 95];
/** The windows a steady-pace stop keeps to: shed.toml's names, their label keys. */
export const PACES: { value: string; key: string }[] = [
  { value: 'off', key: 'ai.spend.paceOff' },
  { value: '5h', key: 'ai.spend.pace5h' },
  { value: 'week', key: 'ai.spend.paceWeek' },
  { value: 'both', key: 'ai.spend.paceBoth' },
];

/** The tab's spending stop as the sheet shows it: each row's choices, and whether it is shed.toml's. */
export interface SpendChoices {
  fiveHour: SettingChoice[];
  week: SettingChoice[];
  pace: SettingChoice[];
  /** The tab has its own (else shed.toml's defaults). */
  own: boolean;
  /** The background agents the stop stopped start again by themselves when it lets go. */
  resumeAgents: boolean;
}

export function spendChoices(ai: AiTab): SpendChoices {
  const spend = ai.spend ?? {};
  const percents = (current: number | undefined) => {
    const at = current ?? 0;
    const list = STOP_AT.includes(at) ? STOP_AT : [...STOP_AT, at].sort((a, b) => a - b);
    return list.map((p) => ({ value: String(p), name: p ? `${p} %` : t('ai.spend.off'), selected: p === at }));
  };
  const pace = spend.pace || 'off';
  return {
    fiveHour: percents(spend.fiveHour ?? undefined),
    week: percents(spend.week ?? undefined),
    pace: PACES.map((p) => ({ value: p.value, name: t(p.key), selected: p.value === pace })),
    own: !!ai.spendOwn,
    resumeAgents: !!ai.resumeAgents,
  };
}

/** The whole spending stop with one row changed, as `AiSettings.spend` takes it. */
export function withSpend(ai: AiTab, row: 'fiveHour' | 'week' | 'pace', value: string): AiSpend {
  const spend: AiSpend = { fiveHour: ai.spend?.fiveHour ?? null, week: ai.spend?.week ?? null, pace: ai.spend?.pace || 'off' };
  if (row === 'pace') return { ...spend, pace: value };
  const n = Number(value);
  return { ...spend, [row]: n > 0 ? n : null };
}

/** At most this many characters of a stopped agent's description. */
export const AGENT_CHARS = 60;

/** The background agents the spending stop stopped, for a line: `“a”, “b”`, each cut to ~60 characters. */
export function agentList(agents: AiStoppedAgent[]): string {
  return agents
    .map((a) => {
      const what = (a.description || a.agent || '').trim().replace(/\s+/g, ' ');
      if (!what) return t('ai.stopped.unnamed');
      return `“${what.length > AGENT_CHARS ? what.slice(0, AGENT_CHARS - 1).trimEnd() + '…' : what}”`;
    })
    .join(', ');
}

/**
 * What the tab says about the background agents the spending stop stopped:
 * while it holds, a line under the hold (`offer` false); once it let go, if
 * they do not start again by themselves, a strip offering Resume Agents and
 * Dismiss (`offer` true); otherwise nothing.
 */
export function stoppedAgentsLine(ai: AiTab): { offer: boolean; text: string } | null {
  const agents = ai.stoppedAgents ?? [];
  if (!agents.length) return null;
  const list = agentList(agents);
  if (ai.held) return { offer: false, text: t(ai.resumeAgents ? 'ai.stopped.heldResume' : 'ai.stopped.heldOffer', { list }) };
  if (ai.resumeAgents) return null;
  return { offer: true, text: t('ai.stopped.offer', { n: agents.length, list }) };
}

/** The spending stop in a few words, for its chip: `Stops at 5h 80 % · week's pace`, or `No stop`. */
export function spendLabel(ai: AiTab): string {
  const s = ai.spend ?? {};
  const parts: string[] = [];
  if (s.fiveHour) parts.push(t('ai.spend.chip5h', { n: s.fiveHour }));
  if (s.week) parts.push(t('ai.spend.chipWeek', { n: s.week }));
  const pace = s.pace || 'off';
  if (pace !== 'off') parts.push(t(`ai.spend.chipPace.${pace}`));
  return parts.length ? t('ai.spend.chip', { what: parts.join(' · ') }) : t('ai.spend.chipNone');
}

/**
 * Before sending while the tab's spending stop holds (and Claude is not at
 * a turn): asks. `true`: send anyway (`force`); `false`: nothing holds;
 * `null`: not now.
 */
export async function askOverLimit(ai: AiTab, busy: boolean, dialogs: Dialogs): Promise<boolean | null> {
  if (!ai.held || busy) return false;
  const ok = await dialogs.confirm({ title: t('ai.spend.askTitle'), body: t('ai.spend.askBody', { why: ai.held }), ok: t('ai.spend.sendAnyway') });
  return ok ? true : null;
}

/** What picking a mode does: nothing (it is the tab's), asks first (Full Auto), or the change. */
export type ModePick = { kind: 'same' } | { kind: 'ask' } | { kind: 'change'; mode: string };

export function pickMode(current: string, value: string): ModePick {
  if (value === current) return { kind: 'same' };
  if (value === FULL_AUTO) return { kind: 'ask' };
  return { kind: 'change', mode: value };
}

/** The folders with `path` added (once). */
export function withFolder(folders: string[], path: string): string[] {
  const bare = (p: string) => p.replace(/\/+$/, '');
  if (!path.trim() || folders.some((f) => bare(f) === bare(path))) return folders;
  return [...folders, path];
}

/** The folders without `path`. */
export function withoutFolder(folders: string[], path: string): string[] {
  return folders.filter((f) => f !== path);
}

/** How long access beyond the fence lasts, as the sheet offers it: its label key, minutes, or the conversation. */
export const GRANT_DURATIONS: { key: string; minutes: number | null; session: boolean }[] = [
  { key: 'ai.fence.for15', minutes: 15, session: false },
  { key: 'ai.fence.for60', minutes: 60, session: false },
  { key: 'ai.fence.for240', minutes: 240, session: false },
  { key: 'ai.fence.forSession', minutes: null, session: true },
  { key: 'ai.fence.forever', minutes: null, session: false },
];

/** A grant beyond the fence in a line: `Claude may read ~/other · 12 min left`. */
export function grantText(g: AiGrant, now: number, home: string): string {
  let left: string;
  if (g.until != null) {
    const s = Math.max(0, g.until - now);
    if (s < 60) left = t('ai.fence.lessThanMin');
    else if (s < 3600) left = t('ai.fence.minLeft', { n: Math.floor(s / 60) });
    else left = t('ai.fence.hLeft', { h: Math.floor(s / 3600), m: Math.floor((s % 3600) / 60) });
  } else {
    left = t(g.thisSession ? 'ai.fence.leftSession' : 'ai.fence.leftForever');
  }
  return t(g.write ? 'ai.fence.grantWrite' : 'ai.fence.grantRead', { path: tildify(g.path, home), left });
}

/** The tab's fence as the sheet shows it: on or off, whose setting, the sandbox, the grants in force. */
export interface FenceChoices {
  on: boolean;
  own: boolean;
  sandboxed: boolean;
  grants: { path: string; text: string }[];
}

export function fenceChoices(ai: AiTab, now: number, home: string): FenceChoices {
  const on = !!ai.fence;
  const grants = on ? (ai.grants ?? []).filter((g) => g.until == null || g.until > now) : [];
  return { on, own: !!ai.fenceOwn, sandboxed: !!ai.sandbox, grants: grants.map((g) => ({ path: g.path, text: grantText(g, now, home) })) };
}

/** The fence chip's words: `Fenced`, `Fenced · files` (no sandbox there), or `Not fenced`. */
export function fenceLabel(ai: AiTab): string {
  if (!ai.fence) return t('ai.fence.chipOff');
  return t(ai.sandbox ? 'ai.fence.chipOn' : 'ai.fence.chipFiles');
}

/** What the sheet works with: the tab as it changes, and what to do. */
export interface SettingsSheetData {
  ai: Signal<AiTab>;
  info: Signal<AiInfo | null>;
  canChange: Signal<boolean>;
  home: Signal<string>;
  change: (change: Omit<AiSettings, 'tab'>) => void;
  /** Full Auto, asked first. */
  fullAuto: () => Promise<void>;
  /** A folder for Claude to work in too, chosen; null: none. */
  pickFolder: () => Promise<string | null>;
  /** Access beyond the fence: a folder, read only or read and write, for a while. */
  grant: (path: string, write: boolean, minutes: number | null, session: boolean) => void;
  revoke: (path: string) => void;
  /** The fence off, asked first. */
  fenceOff: () => Promise<void>;
}

/**
 * The AI tab's settings, from the icon beside Send on narrow screens: the
 * model, its effort, the mode (Full Auto asks first), following edits, the
 * browser and the folders Claude works in besides the tab's.
 */
@Component({
  selector: 'shed-ai-settings-sheet',
  changeDetection: ChangeDetectionStrategy.OnPush,
  imports: [TPipe, Icon],
  template: `
    @let c = choices();
    @let can = d.canChange();
    <div class="dialog-body sheet-body">
      <div class="row">
        <h2 class="grow">{{ 'ai.settings' | t }}</h2>
        <button class="icon-btn" (click)="ref.close()" [attr.aria-label]="'common.close' | t"><shed-icon name="close" [size]="18" /></button>
      </div>

      <section>
        <h3 class="label">{{ 'ai.model' | t }}</h3>
        @for (m of c.models; track m.value) {
          <button class="choice" role="radio" [attr.aria-checked]="m.selected" [class.on]="m.selected" [disabled]="!can" (click)="d.change({ model: m.value })">
            <span class="col grow">
              <span>{{ m.name }}</span>
              @if (m.detail) {
                <span class="dim small">{{ m.detail }}</span>
              }
            </span>
            @if (m.selected) {
              <shed-icon name="check" />
            }
          </button>
        }
      </section>

      @if (c.efforts.length) {
        <section>
          <h3 class="label">{{ 'ai.effort' | t }}</h3>
          <div class="pills" role="radiogroup" [attr.aria-label]="'ai.effort' | t">
            @for (e of c.efforts; track e.value) {
              <button class="pill" role="radio" [attr.aria-checked]="e.selected" [class.on]="e.selected" [disabled]="!can" (click)="d.change({ effort: e.value })">
                {{ e.name }}
              </button>
            }
          </div>
        </section>
      }

      <section>
        <h3 class="label">{{ 'ai.modeTitle' | t }}</h3>
        @for (m of c.modes; track m.value) {
          <button class="choice" role="radio" [attr.aria-checked]="m.selected" [class.on]="m.selected" [disabled]="!can" (click)="mode(m.value)">
            <span class="grow">{{ m.name }}</span>
            @if (m.selected) {
              <shed-icon name="check" />
            }
          </button>
        }
        <button class="choice danger" role="radio" [attr.aria-checked]="c.fullAuto" [class.on]="c.fullAuto" [disabled]="!can" (click)="mode(FULL_AUTO)">
          <span class="col grow">
            <span>{{ 'ai.mode.full' | t }}</span>
            <span class="small">{{ 'ai.fullAuto.short' | t }}</span>
          </span>
          @if (c.fullAuto) {
            <shed-icon name="check" />
          }
        </button>
      </section>

      <section>
        <h3 class="label">{{ 'ai.whileItWorks' | t }}</h3>
        <label class="switch">
          <span class="col grow">
            <span>{{ 'ai.followShort' | t }}</span>
            <span class="dim small">{{ 'ai.follow' | t }}</span>
          </span>
          <input type="checkbox" role="switch" [checked]="c.follow" [disabled]="!can" (change)="d.change({ follow: !c.follow })" />
        </label>
        <label class="switch">
          <span class="col grow">
            <span>{{ 'ai.browserShort' | t }}</span>
            <span class="dim small">{{ 'ai.browser' | t }}</span>
          </span>
          <input type="checkbox" role="switch" [checked]="c.browser" [disabled]="!can" (change)="d.change({ browser: !c.browser })" />
        </label>
      </section>

      <section>
        <h3 class="label">{{ 'ai.spend.title' | t }}</h3>
        @let s = spend();
        @for (row of spendRows; track row.key) {
          <div class="stop-row">
            <span class="stop-name">{{ row.label | t }}</span>
            <div class="pills" role="radiogroup" [attr.aria-label]="row.label | t">
              @for (o of s[row.key]; track o.value) {
                <button class="pill" role="radio" [attr.aria-checked]="o.selected" [class.on]="o.selected" [disabled]="!can" (click)="stop(row.key, o.value)">
                  {{ o.name }}
                </button>
              }
            </div>
          </div>
        }
        <label class="switch">
          <span class="col grow">
            <span>{{ 'ai.spend.resumeAgents' | t }}</span>
            <span class="dim small">{{ 'ai.spend.resumeAgentsDetail' | t }}</span>
          </span>
          <input type="checkbox" role="switch" [checked]="s.resumeAgents" [disabled]="!can" (change)="d.change({ resumeAgents: !s.resumeAgents })" />
        </label>
        <p class="dim small note">{{ (s.own ? 'ai.spend.noteOwn' : 'ai.spend.noteDefault') | t }}</p>
        @if (s.own && can) {
          <button class="btn ghost add" (click)="d.change({ spendDefault: true })">{{ 'ai.spend.useDefaults' | t }}</button>
        }
      </section>

      <section>
        <h3 class="label">{{ 'ai.fence.title' | t }}</h3>
        @let f = fence();
        <label class="switch">
          <span class="col grow">
            <span>{{ 'ai.fence.on' | t }}</span>
            <span class="dim small">{{ (f.on ? (f.sandboxed ? 'ai.fence.detail' : 'ai.fence.detailNoSandbox') : 'ai.fence.detailOff') | t }}</span>
          </span>
          <input type="checkbox" role="switch" [checked]="f.on" [disabled]="!can" (change)="toggleFence()" />
        </label>
        @for (g of f.grants; track g.path) {
          <div class="folder grant-row">
            <shed-icon name="folder" />
            <span class="grow small">{{ g.text }}</span>
            @if (can) {
              <button class="btn ghost small" (click)="d.revoke(g.path)">{{ 'ai.fence.takeBack' | t }}</button>
            }
          </div>
        }
        @if (f.on && can) {
          @if (granting()) {
            <div class="grant">
              <div class="row">
                <input
                  class="input grow mono small"
                  [value]="grantPath()"
                  (input)="grantPath.set($any($event.target).value)"
                  [placeholder]="'ai.fence.pathHint' | t"
                  [attr.aria-label]="'ai.fence.path' | t"
                />
                <button class="btn ghost small" (click)="pickGrant()">{{ 'ai.fence.pick' | t }}</button>
              </div>
              <div class="pills">
                <button class="pill" [class.on]="grantPath() === '~'" (click)="grantPath.set('~')">{{ 'ai.fence.home' | t }}</button>
              </div>
              <div class="pills" role="radiogroup" [attr.aria-label]="'ai.fence.access' | t">
                <button class="pill" role="radio" [attr.aria-checked]="!grantWrite()" [class.on]="!grantWrite()" (click)="grantWrite.set(false)">{{ 'ai.fence.read' | t }}</button>
                <button class="pill" role="radio" [attr.aria-checked]="grantWrite()" [class.on]="grantWrite()" (click)="grantWrite.set(true)">{{ 'ai.fence.write' | t }}</button>
              </div>
              <div class="pills" role="radiogroup" [attr.aria-label]="'ai.fence.howLong' | t">
                @for (o of DURATIONS; track o.key; let i = $index) {
                  <button class="pill" role="radio" [attr.aria-checked]="grantFor() === i" [class.on]="grantFor() === i" (click)="grantFor.set(i)">{{ o.key | t }}</button>
                }
              </div>
              <p class="dim small note">{{ 'ai.fence.note' | t }}</p>
              <div class="row">
                <button class="btn primary small" [disabled]="!grantPath().trim()" (click)="sendGrant()">{{ 'ai.fence.grantOk' | t }}</button>
                <button class="btn ghost small" (click)="granting.set(false)">{{ 'common.cancel' | t }}</button>
              </div>
            </div>
          } @else {
            <button class="btn ghost add" (click)="granting.set(true)"><shed-icon name="plus" />{{ 'ai.fence.grant' | t }}</button>
          }
        }
        @if (f.own && can) {
          <button class="btn ghost add" (click)="d.change({ fenceDefault: true })">{{ 'ai.spend.useDefaults' | t }}</button>
        }
      </section>

      <section>
        <h3 class="label">{{ 'ai.folders' | t }}</h3>
        <div class="folder">
          <shed-icon name="folder" />
          <span class="ellipsis grow mono small">{{ tilde(d.ai().folder) }}</span>
          <span class="dim small">{{ 'ai.folderMain' | t }}</span>
        </div>
        @for (f of c.folders; track f) {
          <div class="folder">
            <shed-icon name="folder" />
            <span class="ellipsis grow mono small">{{ tilde(f) }}</span>
            @if (can) {
              <button class="icon-btn" (click)="dropFolder(f)" [attr.aria-label]="'ai.folderRemove' | t: { folder: tilde(f) }">
                <shed-icon name="close" />
              </button>
            }
          </div>
        }
        @if (can) {
          <button class="btn ghost add" (click)="addFolder()"><shed-icon name="plus" />{{ 'ai.folderAdd' | t }}</button>
        }
        <p class="dim small note">{{ 'ai.foldersNote' | t }}</p>
      </section>
    </div>
  `,
  styles: `
    .sheet-body {
      gap: 14px;
      padding-top: 10px;
    }
    section {
      display: flex;
      flex-direction: column;
      gap: 2px;
    }
    .label {
      margin: 0 0 4px;
      font-size: 11px;
      font-weight: 600;
      letter-spacing: 0.04em;
      text-transform: uppercase;
      color: var(--text-dim);
    }
    .col {
      gap: 0;
    }
    .choice,
    .switch,
    .folder {
      display: flex;
      align-items: center;
      gap: 10px;
      min-height: 44px;
      padding: 4px 10px;
      border: 0;
      border-radius: var(--radius-sm);
      background: transparent;
      color: var(--text);
      font: inherit;
      text-align: left;
    }
    .choice,
    .switch {
      cursor: pointer;
    }
    .choice:hover:not(:disabled),
    .switch:hover {
      background: var(--hover);
    }
    .choice.on {
      background: color-mix(in srgb, var(--accent) 12%, transparent);
    }
    .choice.on shed-icon {
      color: var(--accent);
    }
    .choice.danger,
    .choice.danger shed-icon {
      color: var(--danger);
    }
    .choice.danger.on {
      background: color-mix(in srgb, var(--danger) 12%, transparent);
    }
    .choice:disabled {
      color: var(--text-dim);
      cursor: default;
    }
    .pills {
      display: flex;
      flex-wrap: wrap;
      gap: 6px;
    }
    .pill {
      min-height: 36px;
      min-width: 44px;
      padding: 0 14px;
      border: 1px solid var(--divider);
      border-radius: 18px;
      background: var(--raised);
      color: var(--text);
      font: inherit;
      cursor: pointer;
    }
    .pill.on {
      border-color: var(--accent);
      background: color-mix(in srgb, var(--accent) 16%, var(--raised));
      color: var(--accent);
    }
    .switch input {
      appearance: none;
      position: relative;
      width: 40px;
      height: 24px;
      margin: 0;
      flex: none;
      border-radius: 12px;
      background: var(--divider);
      cursor: pointer;
      transition: background 0.15s;
    }
    .switch input::after {
      content: '';
      position: absolute;
      top: 3px;
      left: 3px;
      width: 18px;
      height: 18px;
      border-radius: 50%;
      background: var(--raised);
      box-shadow: 0 1px 2px rgb(0 0 0 / 30%);
      transition: left 0.15s;
    }
    .switch input:checked {
      background: var(--accent);
    }
    .switch input:checked::after {
      left: 19px;
    }
    .switch input:disabled {
      opacity: 0.5;
      cursor: default;
    }
    .stop-row {
      display: flex;
      flex-direction: column;
      gap: 4px;
      padding: 4px 10px;
    }
    .stop-name {
      font-size: 13px;
    }
    .add {
      align-self: flex-start;
      min-height: 40px;
    }
    .note {
      margin: 2px 10px 0;
    }
    .grant {
      display: flex;
      flex-direction: column;
      gap: 8px;
      padding: 8px 10px;
      border: 1px solid var(--divider);
      border-radius: var(--radius-sm);
    }
    .grant .row {
      display: flex;
      align-items: center;
      gap: 8px;
    }
    .grant .note {
      margin: 0;
    }
  `,
})
export class AiSettingsSheet {
  protected readonly ref = inject<DialogRef<SettingsSheetData, null>>(DialogRef);
  protected readonly d = this.ref.data;
  protected readonly FULL_AUTO = FULL_AUTO;
  protected readonly choices = computed(() => settingsChoices(this.d.ai(), this.d.info()));
  protected readonly spend = computed(() => spendChoices(this.d.ai()));
  protected readonly spendRows: { key: 'fiveHour' | 'week' | 'pace'; label: string }[] = [
    { key: 'fiveHour', label: 'ai.spend.fiveHour' },
    { key: 'week', label: 'ai.spend.week' },
    { key: 'pace', label: 'ai.spend.pace' },
  ];

  protected readonly DURATIONS = GRANT_DURATIONS;
  protected readonly fence = computed(() => fenceChoices(this.d.ai(), Math.floor(Date.now() / 1000), this.d.home()));
  /** The Grant Access form: open, its folder, read and write, how long (an index of `GRANT_DURATIONS`). */
  protected readonly granting = signal(false);
  protected readonly grantPath = signal('');
  protected readonly grantWrite = signal(false);
  protected readonly grantFor = signal(1);

  protected async toggleFence(): Promise<void> {
    if (this.fence().on) await this.d.fenceOff();
    else this.d.change({ fence: true });
  }

  protected async pickGrant(): Promise<void> {
    const path = await this.d.pickFolder();
    if (path) this.grantPath.set(path);
  }

  protected sendGrant(): void {
    const path = this.grantPath().trim();
    const o = GRANT_DURATIONS[this.grantFor()] ?? GRANT_DURATIONS[1]!;
    if (!path) return;
    this.d.grant(path, this.grantWrite(), o.minutes, o.session);
    // Back to the safer choices for the next one: read only, an hour.
    this.granting.set(false);
    this.grantPath.set('');
    this.grantWrite.set(false);
    this.grantFor.set(1);
  }

  protected stop(row: 'fiveHour' | 'week' | 'pace', value: string): void {
    this.d.change({ spend: withSpend(this.d.ai(), row, value) });
  }

  protected tilde(path: string): string {
    return tildify(path, this.d.home());
  }

  protected async mode(value: string): Promise<void> {
    const pick = pickMode(this.d.ai().mode, value);
    if (pick.kind === 'ask') await this.d.fullAuto();
    else if (pick.kind === 'change') this.d.change({ mode: pick.mode });
  }

  protected async addFolder(): Promise<void> {
    const path = await this.d.pickFolder();
    if (!path) return;
    const next = withFolder(this.choices().folders, path);
    if (next !== this.choices().folders) this.d.change({ addDirs: next });
  }

  protected dropFolder(path: string): void {
    this.d.change({ addDirs: withoutFolder(this.choices().folders, path) });
  }
}
