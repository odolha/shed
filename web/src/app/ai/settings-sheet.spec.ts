import { signal } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import type { AiInfo, AiSettings, AiTab } from '../../api/gen/api';
import { DialogRef } from '../../ui/dialog';
import type { Dialogs } from '../../ui/dialog';
import {
  AGENT_CHARS,
  AiSettingsSheet,
  FULL_AUTO,
  agentList,
  askOverLimit,
  fenceChoices,
  fenceLabel,
  grantText,
  pickMode,
  settingsChoices,
  spendChoices,
  spendLabel,
  stoppedAgentsLine,
  withFolder,
  withSpend,
  withoutFolder,
} from './settings-sheet';

const tab = (over: Partial<AiTab> = {}): AiTab => ({ folder: '/home/you/shed', mode: 'default', activity: 'idle', ...over });
const info = {
  models: [
    { value: '', name: 'Default (Opus)', description: 'The default', efforts: ['low', 'high'] },
    { value: 'sonnet', name: 'Sonnet', description: '', efforts: [] },
  ],
  commands: [],
} as unknown as AiInfo;

describe('settingsChoices', () => {
  it('marks the default model when none is set, with its efforts', () => {
    const c = settingsChoices(tab(), info);
    expect(c.models.map((m) => [m.value, m.selected])).toEqual([
      ['', true],
      ['sonnet', false],
    ]);
    expect(c.models[1]?.detail).toBeUndefined();
    expect(c.efforts.map((e) => [e.value, e.selected])).toEqual([
      ['', true],
      ['low', false],
      ['high', false],
    ]);
  });

  it('offers no efforts for a model without them', () => {
    const c = settingsChoices(tab({ model: 'sonnet' }), info);
    expect(c.models.find((m) => m.selected)?.value).toBe('sonnet');
    expect(c.efforts).toEqual([]);
  });

  it('says the mode, Full Auto apart, and keeps a mode it does not know', () => {
    expect(settingsChoices(tab({ mode: 'plan' }), info).modes.find((m) => m.selected)?.value).toBe('plan');
    const full = settingsChoices(tab({ mode: FULL_AUTO }), info);
    expect(full.fullAuto).toBe(true);
    expect(full.modes.some((m) => m.selected)).toBe(false);
    const odd = settingsChoices(tab({ mode: 'dontAsk' }), info);
    expect(odd.modes.at(-1)).toEqual({ value: 'dontAsk', name: 'dontAsk', selected: true });
  });

  it('works before Claude Code says what models it has', () => {
    const c = settingsChoices(tab({ model: 'opus' }), null);
    expect(c.models).toEqual([{ value: 'opus', name: 'opus', selected: true }]);
    expect(c.efforts).toEqual([]);
  });

  it('carries the switches and folders', () => {
    const c = settingsChoices(tab({ follow: true, browser: false, addDirs: ['/srv/data'] }), info);
    expect([c.follow, c.browser, c.folders]).toEqual([true, false, ['/srv/data']]);
  });
});

describe('pickMode', () => {
  it('asks first for Full Auto, does nothing for the same, changes the rest', () => {
    expect(pickMode('default', FULL_AUTO)).toEqual({ kind: 'ask' });
    expect(pickMode(FULL_AUTO, FULL_AUTO)).toEqual({ kind: 'same' });
    expect(pickMode('plan', 'plan')).toEqual({ kind: 'same' });
    expect(pickMode(FULL_AUTO, 'plan')).toEqual({ kind: 'change', mode: 'plan' });
  });
});

describe('folders', () => {
  it('adds a folder once, trailing slash or not', () => {
    expect(withFolder(['/a'], '/b')).toEqual(['/a', '/b']);
    const same = ['/a'];
    expect(withFolder(same, '/a/')).toBe(same);
    expect(withFolder(same, '  ')).toBe(same);
    expect(withoutFolder(['/a', '/b'], '/a')).toEqual(['/b']);
  });
});

describe('spendChoices', () => {
  it('shows the stop as set, from shed.toml or the tab', () => {
    const c = spendChoices(tab({ spend: { fiveHour: 80, week: null, pace: 'week' }, spendOwn: true }));
    expect(c.fiveHour.find((o) => o.selected)?.name).toBe('80 %');
    expect(c.week.find((o) => o.selected)?.value).toBe('0');
    expect(c.pace.find((o) => o.selected)?.value).toBe('week');
    expect(c.own).toBe(true);
    // A percentage set in shed.toml that the sheet does not offer is shown too.
    expect(spendChoices(tab({ spend: { fiveHour: 85, pace: 'off' } })).fiveHour.map((o) => o.value)).toContain('85');
    expect(spendChoices(tab()).pace.find((o) => o.selected)?.value).toBe('off');
  });

  it('shows whether stopped agents start again by themselves', () => {
    expect(spendChoices(tab()).resumeAgents).toBe(false);
    expect(spendChoices(tab({ resumeAgents: true })).resumeAgents).toBe(true);
  });

  it('changes one row and keeps the others', () => {
    const ai = tab({ spend: { fiveHour: 80, week: 90, pace: 'off' } });
    expect(withSpend(ai, 'week', '0')).toEqual({ fiveHour: 80, week: null, pace: 'off' });
    expect(withSpend(ai, 'pace', 'both')).toEqual({ fiveHour: 80, week: 90, pace: 'both' });
    expect(withSpend(tab(), 'fiveHour', '70')).toEqual({ fiveHour: 70, week: null, pace: 'off' });
  });
});

describe('askOverLimit', () => {
  const dialogs = (answer: boolean) => ({ confirm: async () => answer }) as unknown as Dialogs;
  it('asks only while the stop holds and Claude is not at a turn', async () => {
    expect(await askOverLimit(tab(), false, dialogs(false))).toBe(false);
    expect(await askOverLimit(tab({ held: '5-hour usage reached 82 %' }), true, dialogs(false))).toBe(false);
    expect(await askOverLimit(tab({ held: '5-hour usage reached 82 %' }), false, dialogs(true))).toBe(true);
    expect(await askOverLimit(tab({ held: '5-hour usage reached 82 %' }), false, dialogs(false))).toBe(null);
  });
});

describe('spendLabel', () => {
  it('says the stop shortly', () => {
    expect(spendLabel(tab())).toBe('No stop');
    expect(spendLabel(tab({ spend: { fiveHour: 80, week: null, pace: 'week' } }))).toBe("Stops at 5h 80 % · week's pace");
  });
});

describe('stopped agents', () => {
  const two = [{ description: 'Look around', agent: 'Explore' }, { description: 'Run the tests' }];

  it('are listed quoted, long ones cut', () => {
    expect(agentList(two)).toBe('“Look around”, “Run the tests”');
    expect(agentList([{ description: '', agent: 'Explore' }, { description: '' }])).toBe('“Explore”, an agent');
    const long = agentList([{ description: 'x'.repeat(100) }]);
    expect(long.length).toBe(AGENT_CHARS + 2);
    expect(long.endsWith('…”')).toBe(true);
  });

  it('show nothing when none were stopped', () => {
    expect(stoppedAgentsLine(tab())).toBeNull();
    expect(stoppedAgentsLine(tab({ held: 'x', stoppedAgents: [] }))).toBeNull();
  });

  it('are named under the hold, saying whether they start again by themselves', () => {
    expect(stoppedAgentsLine(tab({ held: 'x', stoppedAgents: two, resumeAgents: true }))).toEqual({
      offer: false,
      text: 'Also stopped: “Look around”, “Run the tests” — they start again when the limit lets go.',
    });
    expect(stoppedAgentsLine(tab({ held: 'x', stoppedAgents: two }))).toEqual({
      offer: false,
      text: 'Also stopped: “Look around”, “Run the tests” — Resume Agents once it lets go.',
    });
  });

  it('are offered to resume once the stop lets go, unless they resume by themselves', () => {
    expect(stoppedAgentsLine(tab({ stoppedAgents: two }))).toEqual({
      offer: true,
      text: 'The spending limit stopped 2 background agents: “Look around”, “Run the tests”.',
    });
    expect(stoppedAgentsLine(tab({ stoppedAgents: two.slice(0, 1) }))?.text).toBe('The spending limit stopped a background agent: “Look around”.');
    expect(stoppedAgentsLine(tab({ stoppedAgents: two, resumeAgents: true }))).toBeNull();
  });
});

describe('AiSettingsSheet', () => {
  it('turns resuming stopped agents on and off', () => {
    const changes: Omit<AiSettings, 'tab'>[] = [];
    const data = {
      ai: signal(tab({ resumeAgents: true })),
      info: signal(null),
      canChange: signal(true),
      home: signal('/home/you'),
      change: (c: Omit<AiSettings, 'tab'>) => changes.push(c),
      fullAuto: async () => undefined,
      pickFolder: async () => null,
      grant: () => undefined,
      revoke: () => undefined,
      fenceOff: async () => undefined,
    };
    TestBed.configureTestingModule({ providers: [{ provide: DialogRef, useValue: new DialogRef(data, () => undefined) }] });
    const f = TestBed.createComponent(AiSettingsSheet);
    f.detectChanges();
    const el = f.nativeElement as HTMLElement;
    const row = [...el.querySelectorAll('label.switch')].find((l) => l.textContent?.includes('Resume stopped agents when the limit lets go'));
    const box = row?.querySelector('input') as HTMLInputElement;
    expect(box.checked).toBe(true);
    box.click();
    expect(changes).toEqual([{ resumeAgents: false }]);
  });

  it('grants access beyond the fence, takes it back, and asks before turning the fence off', async () => {
    const now = Math.floor(Date.now() / 1000);
    const grants: unknown[][] = [];
    const revoked: string[] = [];
    let offAsked = 0;
    const changes: Omit<AiSettings, 'tab'>[] = [];
    const ai = signal(tab({ fence: true, sandbox: true, grants: [{ path: '/home/you/notes', write: false, until: now + 1800, thisSession: false }] }));
    const data = {
      ai,
      info: signal(null),
      canChange: signal(true),
      home: signal('/home/you'),
      change: (c: Omit<AiSettings, 'tab'>) => changes.push(c),
      fullAuto: async () => undefined,
      pickFolder: async () => '/home/you/other',
      grant: (...args: unknown[]) => grants.push(args),
      revoke: (path: string) => revoked.push(path),
      fenceOff: async () => {
        offAsked++;
      },
    };
    TestBed.configureTestingModule({ providers: [{ provide: DialogRef, useValue: new DialogRef(data, () => undefined) }] });
    const f = TestBed.createComponent(AiSettingsSheet);
    f.detectChanges();
    const el = f.nativeElement as HTMLElement;
    const button = (text: string) => [...el.querySelectorAll('button')].find((b) => b.textContent?.trim() === text) as HTMLButtonElement;
    // The grant in force, with Take Back.
    const row = el.querySelector('.grant-row');
    expect(row?.textContent).toContain('Claude may read ~/notes');
    (row?.querySelector('button') as HTMLButtonElement).click();
    expect(revoked).toEqual(['/home/you/notes']);
    // Grant Access…: a folder picked, read and write, 4 hours.
    button('Grant Access…').click();
    f.detectChanges();
    expect(button('Grant').disabled).toBe(true);
    button('Choose…').click();
    await f.whenStable();
    f.detectChanges();
    button('Read & write').click();
    button('4 hours').click();
    f.detectChanges();
    button('Grant').click();
    expect(grants).toEqual([['/home/you/other', true, 240, false]]);
    // The whole home folder, for this conversation.
    f.detectChanges();
    button('Grant Access…').click();
    f.detectChanges();
    button('Whole home folder').click();
    button('This conversation').click();
    f.detectChanges();
    button('Grant').click();
    expect(grants[1]).toEqual(['~', false, null, true]);
    // The fence off asks first (the tab's own call); on again is just a change.
    f.detectChanges();
    const fence = [...el.querySelectorAll('label.switch')].find((l) => l.textContent?.includes('Fenced'))?.querySelector('input') as HTMLInputElement;
    expect(fence.checked).toBe(true);
    fence.click();
    await f.whenStable();
    expect(offAsked).toBe(1);
    ai.set(tab({ fence: false, fenceOwn: true }));
    f.detectChanges();
    fence.click();
    expect(changes).toEqual([{ fence: true }]);
    expect(button('Grant Access…')).toBeUndefined();
  });
});

describe('the fence', () => {
  const now = 1_800_000_000;
  it('says each grant and its time left', () => {
    const g = (over = {}) => ({ path: '/home/you/other', write: false, until: null, thisSession: false, ...over });
    expect(grantText(g({ until: now + 30 * 60 + 5 }), now, '/home/you')).toBe('Claude may read ~/other · 30 min left');
    expect(grantText(g({ write: true, until: now + 2 * 3600 + 600 }), now, '/home/you')).toBe('Claude may read and change ~/other · 2 h 10 min left');
    expect(grantText(g({ until: now + 20 }), now, '/home/you')).toBe('Claude may read ~/other · under a minute left');
    expect(grantText(g({ thisSession: true }), now, '/home/you')).toBe('Claude may read ~/other · for this conversation');
    expect(grantText(g(), now, '/home/you')).toBe('Claude may read ~/other · until you take it back');
  });

  it('shows grants in force only while fenced, and says how it is', () => {
    const grants = [
      { path: '/a', write: false, until: now + 60, thisSession: false },
      { path: '/old', write: true, until: now - 1, thisSession: false },
    ];
    const on = fenceChoices(tab({ fence: true, sandbox: true, grants }), now, '/home/you');
    expect(on.grants.map((g) => g.path)).toEqual(['/a']);
    expect(on.on && on.sandboxed && !on.own).toBe(true);
    expect(fenceChoices(tab({ fence: false, fenceOwn: true, grants }), now, '').grants).toEqual([]);
    expect(fenceLabel(tab({ fence: true, sandbox: true }))).toBe('Fenced');
    expect(fenceLabel(tab({ fence: true, sandbox: false }))).toBe('Fenced · files');
    expect(fenceLabel(tab({ fence: false }))).toBe('Not fenced');
  });
});
