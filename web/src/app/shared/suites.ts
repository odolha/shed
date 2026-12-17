/**
 * Suites: named lists of benches (by name, running or closed) that work
 * together. Switching to one (`SwitchSuite`) closes the running benches
 * outside it and opens its closed ones; "All Benches" (no suite) closes
 * nothing.
 */

import type { Bench, Suite, WorkspaceState } from '../../api/gen/api';
import { t } from '../../i18n/i18n';

type Suites = Pick<WorkspaceState, 'suites' | 'suite'>;

/** The current suite, if the workspace has one by that name. */
export function currentSuite(state: Suites | undefined): Suite | undefined {
  const name = state?.suite;
  if (name === null || name === undefined) return undefined;
  return (state?.suites ?? []).find((s) => s.name === name);
}

/** The bench is in the suite. */
export function inSuite(suite: Suite, bench: string): boolean {
  return (suite.benches ?? []).includes(bench);
}

/**
 * The benches switching to `suite` closes (null: All Benches, none): the
 * running ones outside it that are not closing already.
 */
export function closedBySwitch(state: Pick<WorkspaceState, 'benches' | 'suites'> | undefined, suite: string | null): Bench[] {
  if (suite === null || !state) return [];
  const target = (state.suites ?? []).find((s) => s.name === suite);
  if (!target) return [];
  return state.benches.filter((b) => !b.closing && !inSuite(target, b.name));
}

/** Names as a sentence's list: "api", "api and web", "api, web and docs". */
export function nameList(names: string[]): string {
  if (names.length <= 1) return names[0] ?? '';
  return t('common.nameList', { rest: names.slice(0, -1).join(', '), last: names[names.length - 1] });
}
