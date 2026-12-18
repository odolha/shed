/**
 * Find in the open conversation: what of each entry is searched, the matches
 * in order, which is current, and the same matches in what is drawn (for the
 * highlights). Pure but for `domMatches`, which only reads a DOM it is given.
 *
 * The app holds the whole conversation (its first transcript has every
 * entry; the tab only draws the latest ones), so finding works on all of it
 * here, with nothing to load: going to a match in an earlier entry draws the
 * entries down to it.
 *
 * Only what shows unfolded is searched: your prompts, Claude's answers (their
 * Markdown, code blocks too), a tool's line (its summary), a note's title and
 * the notices. Thinking, tools' inputs and outputs, notes' details and the
 * permission cards are not, so nothing folded ever has to be opened to show
 * a match (long text is not folded in the web app's entries).
 */

import type { AiEntry, AiFoundHit } from '../../api/gen/api';
import { runTitle } from './runs';

/** A match: the `k`th occurrence (from 0) in entry `entry`'s searchable text. */
export interface FindMatch {
  entry: number;
  k: number;
}

/** Where a hit of search-all goes: its session, the words found, the message (none: the first match). */
export interface FindTarget {
  session: string;
  query: string;
  hit: Pick<AiFoundHit, 'role' | 'excerpt' | 'nth'> | null;
}

/** What of an entry is searched; '' for entries that are not. */
export function searchableText(e: AiEntry | undefined): string {
  switch (e?.type) {
    case 'User':
      return e.content.text;
    case 'Assistant':
      return e.content.text;
    case 'Tool':
      // Its line: a run's card shows its title.
      return e.content.run ? runTitle(e.content) : e.content.summary || e.content.name;
    case 'Note':
      return e.content.title;
    case 'Notice':
      return e.content.text;
    default:
      return '';
  }
}

/**
 * `s` lowercased, keeping its length: a character whose lowercase is longer
 * or shorter (a few, as `İ`) stays as it is, so indices into the result are
 * indices into `s`. Right for ASCII and the usual accented letters.
 */
export function foldCase(s: string): string {
  const low = s.toLowerCase();
  if (low.length === s.length) return low;
  let out = '';
  for (const ch of s) {
    const l = ch.toLowerCase();
    out += l.length === ch.length ? l : ch;
  }
  return out;
}

/** Where `query` starts in `text`, without overlaps; case-insensitive unless asked. */
export function occurrences(text: string, query: string, caseSensitive = false): number[] {
  if (!query || !text) return [];
  const hay = caseSensitive ? text : foldCase(text);
  const needle = caseSensitive ? query : foldCase(query);
  const out: number[] = [];
  for (let at = hay.indexOf(needle); at >= 0; at = hay.indexOf(needle, at + needle.length))
    out.push(at);
  return out;
}

/** Every match of the conversation, in order. */
export function findMatches(
  entries: readonly AiEntry[],
  query: string,
  caseSensitive = false,
): FindMatch[] {
  const out: FindMatch[] = [];
  if (!query) return out;
  entries.forEach((e, entry) => {
    const n = occurrences(searchableText(e), query, caseSensitive).length;
    for (let k = 0; k < n; k++) out.push({ entry, k });
  });
  return out;
}

/** The match to start at: the first at or after the entry at the top of the view, else the last; -1: none. */
export function firstFrom(matches: readonly FindMatch[], top: number): number {
  if (!matches.length) return -1;
  const i = matches.findIndex((m) => m.entry >= top);
  return i >= 0 ? i : matches.length - 1;
}

/** The next (`+1`) or previous (`-1`) match, around the ends. */
export function stepMatch(current: number, count: number, dir: 1 | -1): number {
  if (count <= 0) return -1;
  if (current < 0) return dir > 0 ? 0 : count - 1;
  return (current + dir + count) % count;
}

/** The same match after the matches changed (`-1`: it is gone). */
export function sameMatch(matches: readonly FindMatch[], m: FindMatch | null): number {
  if (!m) return -1;
  return matches.findIndex((x) => x.entry === m.entry && x.k === m.k);
}

const collapse = (s: string) => s.replace(/\s+/g, ' ').trim();

/**
 * The match a hit of search-all points at: the first entry of the hit's role
 * whose text (whitespace collapsed) holds its excerpt (without the `…` where
 * it was cut), then the hit's `nth` match in it (the last if it has fewer).
 * `-1`: no entry holds it, or no match.
 */
export function locateHit(
  matches: readonly FindMatch[],
  entries: readonly AiEntry[],
  hit: Pick<AiFoundHit, 'role' | 'excerpt' | 'nth'>,
): number {
  const type = hit.role === 'user' ? 'User' : hit.role === 'assistant' ? 'Assistant' : null;
  const excerpt = collapse(hit.excerpt.endsWith('…') ? hit.excerpt.slice(0, -1) : hit.excerpt);
  const entry = entries.findIndex(
    (e) => e.type === type && collapse(searchableText(e)).includes(excerpt),
  );
  if (entry < 0) return -1;
  const mine = matches.map((m, i) => ({ m, i })).filter((x) => x.m.entry === entry);
  if (!mine.length) return -1;
  return mine[Math.min(Math.max(0, hit.nth), mine.length - 1)]!.i;
}

/** A match in the drawn text: where it starts and ends, as a DOM Range would. */
export interface DomMatch {
  startNode: Text;
  startOffset: number;
  endNode: Text;
  endOffset: number;
}

/** The parts of an entry that are searched carry this attribute. */
export const FIND_ATTR = 'data-find';

/** Text in these is not part of what is searched (the Copy on code blocks). */
const SKIP = 'button, [data-copy]';

/**
 * The matches in what an entry draws: the text of each of its `[data-find]`
 * parts in order, a match possibly spanning several text nodes (Markdown's
 * `**x**`). As the source and what is drawn differ (Markdown), these may be
 * fewer or more than the entry's matches; the current one is taken by its
 * place, clamped.
 */
export function domMatches(root: Element, query: string, caseSensitive = false): DomMatch[] {
  const out: DomMatch[] = [];
  if (!query) return out;
  const parts = root.matches(`[${FIND_ATTR}]`)
    ? [root]
    : Array.from(root.querySelectorAll(`[${FIND_ATTR}]`));
  for (const part of parts) {
    // A part inside another is walked with it.
    if (parts.some((p) => p !== part && p.contains(part))) continue;
    const nodes: Text[] = [];
    const starts: number[] = [];
    let text = '';
    const doc = part.ownerDocument;
    const walker = doc.createTreeWalker(part, 4 /* NodeFilter.SHOW_TEXT */, {
      acceptNode: (n) => {
        const skip = n.parentElement?.closest(SKIP);
        return skip && part.contains(skip) ? 2 /* FILTER_REJECT */ : 1; /* FILTER_ACCEPT */
      },
    });
    for (let n = walker.nextNode(); n; n = walker.nextNode()) {
      nodes.push(n as Text);
      starts.push(text.length);
      text += (n as Text).data;
    }
    if (!nodes.length) continue;
    // The node holding offset `at` (an end at a node's end stays in it).
    const locate = (at: number, end: boolean): [Text, number] => {
      let i = nodes.length - 1;
      while (i > 0 && (end ? starts[i]! >= at : starts[i]! > at)) i--;
      return [nodes[i]!, at - starts[i]!];
    };
    for (const at of occurrences(text, query, caseSensitive)) {
      const [startNode, startOffset] = locate(at, false);
      const [endNode, endOffset] = locate(at + query.length, true);
      out.push({ startNode, startOffset, endNode, endOffset });
    }
  }
  return out;
}

/** A snippet cut into plain and matched pieces, from its ranges (start, end, start, end…). */
export function segments(
  text: string,
  ranges: readonly number[],
): { text: string; mark: boolean }[] {
  const out: { text: string; mark: boolean }[] = [];
  let at = 0;
  for (let i = 0; i + 1 < ranges.length; i += 2) {
    const start = Math.max(at, Math.min(text.length, ranges[i]!));
    const end = Math.max(start, Math.min(text.length, ranges[i + 1]!));
    if (start > at) out.push({ text: text.slice(at, start), mark: false });
    if (end > start) out.push({ text: text.slice(start, end), mark: true });
    at = end;
  }
  if (at < text.length) out.push({ text: text.slice(at), mark: false });
  return out;
}
