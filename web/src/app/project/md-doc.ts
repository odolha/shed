/**
 * A Markdown file read for its View: GitHub's flavour, as Shed's desktop
 * reads it (`shed_markdown::parse_doc`): headings with GitHub's anchors,
 * lists (nested, ordered, tasks), quotes and GitHub's alerts, tables with
 * their alignment, code, diagrams and math (drawn by the workspace),
 * footnotes at the end, front matter as YAML, the file's own pictures, and
 * HTML as the words it holds (`<br>`, `<img>`, `<b>`, `<kbd>`… kept).
 *
 * Only data comes out: the View builds its elements from it, so nothing of
 * the file is ever set as HTML. Links are sorted here: the web's open
 * elsewhere, `#anchors` go to a heading, other files of the project open in
 * the tab; anything else (`javascript:`, `file:`, outside the project) is
 * not a link at all.
 *
 * `marked` reads the blocks and spans, with extensions of this file's own
 * for footnotes and math (a `Marked` of its own: the AI tab's is untouched).
 */

import { Marked, type Token, type Tokens, type TokenizerExtension } from 'marked';

/** A piece of text and how it is set. */
export interface Run {
  text: string;
  b?: boolean;
  i?: boolean;
  s?: boolean;
  code?: boolean;
  /** TeX, as written (`$…$`). */
  math?: boolean;
  /** A line break (its text is empty). */
  br?: boolean;
  /** A footnote's number. */
  sup?: boolean;
  link?: MdLink;
}

export type MdLink =
  | { kind: 'web'; href: string }
  | { kind: 'anchor'; anchor: string }
  /** A file of the project, by its path from the project's folder. */
  | { kind: 'file'; path: string; anchor: string | null };

export type AlertKind = 'note' | 'tip' | 'important' | 'warning' | 'caution';
export type Align = 'left' | 'center' | 'right' | null;
export type DiagramKind = 'mermaid' | 'dot';

export interface ListItem {
  /** A task's state, or null for a plain item. */
  task: boolean | null;
  blocks: MdBlock[];
}

export interface Footnote {
  number: number;
  label: string;
  anchor: string;
  runs: Run[];
}

export type MdBlock =
  | { t: 'heading'; level: number; runs: Run[]; anchor: string }
  | { t: 'para'; runs: Run[] }
  | { t: 'list'; ordered: boolean; start: number; items: ListItem[] }
  | { t: 'quote'; alert: AlertKind | null; blocks: MdBlock[] }
  | { t: 'code'; lang: string; code: string }
  | { t: 'diagram'; kind: DiagramKind; source: string }
  | { t: 'math'; tex: string }
  | { t: 'table'; align: Align[]; header: Run[][]; rows: Run[][][] }
  | { t: 'rule' }
  /** A picture of the project's (`path`), or null when it is outside it. */
  | { t: 'image'; path: string | null; url: string; alt: string; link: MdLink | null }
  | { t: 'footnotes'; items: Footnote[] };

/** File names shown as Markdown. */
export function isMarkdown(path: string): boolean {
  return /\.(md|markdown|mdown|mkd|mdx)$/i.test(path);
}

/** Pictures by their names. */
const PICTURE = /\.(png|jpe?g|gif|webp|svg)$/i;

// ------------------------------------------------------------------ paths

/** The folder of a path (`''` for the project's folder). */
function dirOf(path: string): string {
  const i = path.lastIndexOf('/');
  return i < 0 ? '' : path.slice(0, i);
}

/** `rel` from folder `dir`, as a path from the project's folder; null if it leaves it. */
export function joinPath(dir: string, rel: string): string | null {
  const parts = rel.startsWith('/') ? [] : dir.split('/').filter(Boolean);
  for (const p of rel.split('/')) {
    if (p === '' || p === '.') continue;
    if (p === '..') {
      if (!parts.length) return null;
      parts.pop();
    } else parts.push(p);
  }
  return parts.join('/');
}

function decode(s: string): string {
  try {
    return decodeURIComponent(s);
  } catch {
    return s;
  }
}

/** Where a link written in file `from` goes, or null if it is not one to follow. */
export function resolveLink(href: string, from: string): MdLink | null {
  const h = href.trim();
  if (/^(https?:\/\/|mailto:)/i.test(h)) return { kind: 'web', href: h };
  if (h.startsWith('#')) return h.length > 1 ? { kind: 'anchor', anchor: decode(h.slice(1)) } : null;
  // Any other scheme (javascript:, data:, file:…) or another host.
  if (/^[a-z][a-z0-9+.-]*:/i.test(h) || h.startsWith('//')) return null;
  const hash = h.indexOf('#');
  const anchor = hash < 0 ? null : decode(h.slice(hash + 1)) || null;
  const pathPart = (hash < 0 ? h : h.slice(0, hash)).replace(/\?.*$/, '');
  if (!pathPart) return anchor ? { kind: 'anchor', anchor } : null;
  // A folder: nothing to open in the viewer.
  if (pathPart.endsWith('/')) return null;
  const path = joinPath(dirOf(from), decode(pathPart));
  if (!path) return null;
  if (path === from && anchor) return { kind: 'anchor', anchor };
  return { kind: 'file', path, anchor };
}

// ------------------------------------------------------------------ anchors

/** A heading's anchor as GitHub makes it: lower case, punctuation left out, spaces as hyphens. */
export function slug(heading: string): string {
  let out = '';
  for (const c of heading.trim()) {
    if (c === ' ') out += '-';
    else if (c === '-' || c === '_' || /[\p{L}\p{N}\p{M}]/u.test(c)) out += c;
  }
  return out.toLowerCase();
}

/** The text of runs, without how it is set. */
export function plain(runs: readonly Run[]): string {
  return runs.map((r) => (r.br ? '\n' : r.text)).join('');
}

// ------------------------------------------------------------------ HTML's words

const ENTITIES: Record<string, string> = {
  amp: '&', lt: '<', gt: '>', quot: '"', apos: "'", nbsp: ' ', copy: '©', reg: '®', mdash: '—', ndash: '–', hellip: '…', middot: '·', times: '×',
};

/** HTML's character references, as the characters. */
export function decodeEntities(s: string): string {
  if (!s.includes('&')) return s;
  return s.replace(/&(#x[0-9a-f]{1,6}|#[0-9]{1,7}|[a-z]{2,8});/gi, (m, e: string) => {
    if (e[0] === '#') {
      const n = e[1] === 'x' || e[1] === 'X' ? parseInt(e.slice(2), 16) : parseInt(e.slice(1), 10);
      return n > 0 && n <= 0x10ffff && !(n >= 0xd800 && n <= 0xdfff) ? String.fromCodePoint(n) : m;
    }
    return ENTITIES[e.toLowerCase()] ?? m;
  });
}

/** An attribute's value in a tag's inside (`img src="x"`). */
function attr(tag: string, name: string): string | null {
  const re = new RegExp(`(?:^|\\s)${name}\\s*=\\s*(?:"([^"]*)"|'([^']*)'|([^\\s"'>]+))`, 'i');
  const m = re.exec(tag);
  return m ? decodeEntities(m[1] ?? m[2] ?? m[3] ?? '') : null;
}

const BREAKING = new Set(['br', 'p', 'div', 'li', 'tr', 'summary', 'details', 'h1', 'h2', 'h3', 'h4', 'h5', 'h6', 'hr', 'table', 'ul', 'ol', 'blockquote', 'pre']);

// ------------------------------------------------------------------ marked

/** Footnotes' texts by label, while a document is read (marked is synchronous). */
let defined = new Map<string, string>();

const footnoteRef: TokenizerExtension = {
  name: 'footnoteRef',
  level: 'inline',
  start(src) {
    const i = src.indexOf('[^');
    return i < 0 ? undefined : i;
  },
  tokenizer(src) {
    const m = /^\[\^([^\]\s]+)\]/.exec(src);
    if (!m || !defined.has(m[1]!)) return undefined;
    return { type: 'footnoteRef', raw: m[0], label: m[1]! };
  },
};

const mathBlock: TokenizerExtension = {
  name: 'mathBlock',
  level: 'block',
  start(src) {
    return /^ {0,3}\$\$/m.exec(src)?.index;
  },
  tokenizer(src) {
    const m = /^ {0,3}\$\$([\s\S]+?)\$\$[ \t]*(?:\n+|$)/.exec(src);
    if (!m) return undefined;
    return { type: 'mathBlock', raw: m[0], text: m[1]!.trim() };
  },
};

const mathInline: TokenizerExtension = {
  name: 'math',
  level: 'inline',
  start(src) {
    const i = src.indexOf('$');
    return i < 0 ? undefined : i;
  },
  tokenizer(src) {
    const display = /^\$\$((?:\\.|[^$\\])+?)\$\$/.exec(src);
    if (display) return { type: 'math', raw: display[0], text: display[1]!.trim(), display: true };
    const m = /^\$(?![\s$])((?:\\.|[^$\\\n])+?)(?<!\s)\$(?!\d)/.exec(src);
    if (!m) return undefined;
    return { type: 'math', raw: m[0], text: m[1]!, display: false };
  },
};

const doc = new Marked({ gfm: true, breaks: false, async: false });
doc.use({ extensions: [footnoteRef, mathBlock, mathInline] });

// ------------------------------------------------------------------ reading

/** Front matter: `---` lines at the very top. */
const FRONT = /^---[ \t]*\r?\n([\s\S]*?)\r?\n(?:---|\.\.\.)[ \t]*(?:\r?\n|$)/;
const FENCE = /^ {0,3}(`{3,}|~{3,})/;
const DEF = /^ {0,3}\[\^([^\]\s]+)\]:[ \t]?(.*)$/;

/** Footnotes' definitions taken out of the text (not inside code), by label. */
function takeFootnotes(text: string): { text: string; defs: Map<string, string> } {
  const lines = text.split('\n');
  const defs = new Map<string, string>();
  let fence: string | null = null;
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i]!;
    const f = FENCE.exec(line);
    if (fence) {
      if (f && f[1]![0] === fence[0] && f[1]!.length >= fence.length) fence = null;
      continue;
    }
    if (f) {
      fence = f[1]!;
      continue;
    }
    const d = DEF.exec(line);
    if (!d) continue;
    const body = [d[2]!];
    lines[i] = '';
    let j = i + 1;
    while (j < lines.length) {
      const l = lines[j]!;
      if (!l.trim()) {
        // A later paragraph of the note is indented.
        const next = lines.slice(j + 1).find((x) => x.trim());
        if (next !== undefined && /^( {4}|\t)/.test(next)) {
          body.push('');
          lines[j++] = '';
          continue;
        }
        break;
      }
      if (/^( {4}|\t)/.test(l)) body.push(l.replace(/^( {4}|\t)/, ''));
      else if (DEF.exec(l) || body[body.length - 1] === '') break;
      else body.push(l);
      lines[j++] = '';
    }
    if (!defs.has(d[1]!)) defs.set(d[1]!, body.join('\n'));
    i = j - 1;
  }
  return { text: lines.join('\n'), defs };
}

/** How text is set, as tags open and close. */
interface Style {
  b: number;
  i: number;
  s: number;
  code: number;
}

/** Where runs go: a paragraph being made, and the blocks it ends up in. */
interface Out {
  blocks: MdBlock[];
  runs: Run[];
  /** Headings and table cells: pictures and display math stay in the text. */
  inline: boolean;
}

class Reader {
  /** Footnotes' labels in the order they are first referred to. */
  readonly referred: string[] = [];

  constructor(
    private readonly from: string,
    private readonly defs: Map<string, string>,
  ) {}

  blocks(tokens: readonly Token[]): MdBlock[] {
    const out: MdBlock[] = [];
    for (const tok of tokens) this.block(tok, out);
    return out;
  }

  private block(tok: Token, out: MdBlock[]): void {
    switch (tok.type) {
      case 'heading': {
        const h = tok as Tokens.Heading;
        out.push({ t: 'heading', level: h.depth, runs: this.inlineRuns(h.tokens), anchor: '' });
        break;
      }
      case 'paragraph':
      case 'text': {
        const p = tok as Tokens.Paragraph | Tokens.Text;
        const o: Out = { blocks: out, runs: [], inline: false };
        if (p.tokens) this.inline(p.tokens, o, newStyle(), null);
        else this.push(o, decodeEntities(p.text), newStyle(), null);
        this.flush(o);
        break;
      }
      case 'list': {
        const l = tok as Tokens.List;
        out.push({
          t: 'list',
          ordered: l.ordered,
          start: typeof l.start === 'number' ? l.start : 1,
          items: l.items.map((it) => ({ task: it.task ? !!it.checked : null, blocks: this.blocks(it.tokens.filter((x) => x.type !== 'checkbox')) })),
        });
        break;
      }
      case 'blockquote': {
        const q = tok as Tokens.Blockquote;
        const m = /^\[!(NOTE|TIP|IMPORTANT|WARNING|CAUTION)\][ \t]*(?:\n|$)/i.exec(q.text);
        if (m) {
          const rest = q.text.slice(m[0].length);
          out.push({ t: 'quote', alert: m[1]!.toLowerCase() as AlertKind, blocks: this.blocks(doc.lexer(rest)) });
        } else {
          out.push({ t: 'quote', alert: null, blocks: this.blocks(q.tokens) });
        }
        break;
      }
      case 'code': {
        const c = tok as Tokens.Code;
        const lang = (c.lang ?? '').trim().split(/\s+/)[0] ?? '';
        const code = c.text;
        switch (lang.toLowerCase()) {
          case 'mermaid':
            out.push({ t: 'diagram', kind: 'mermaid', source: code });
            break;
          case 'dot':
          case 'graphviz':
          case 'gv':
            out.push({ t: 'diagram', kind: 'dot', source: code });
            break;
          case 'math':
          case 'latex':
          case 'tex':
            out.push({ t: 'math', tex: code.trim() });
            break;
          default:
            out.push({ t: 'code', lang, code });
        }
        break;
      }
      case 'mathBlock':
        out.push({ t: 'math', tex: (tok as Tokens.Generic)['text'] as string });
        break;
      case 'table': {
        const t = tok as Tokens.Table;
        out.push({
          t: 'table',
          align: t.align.map((a) => a ?? null),
          header: t.header.map((c) => this.inlineRuns(c.tokens)),
          rows: t.rows.map((r) => r.map((c) => this.inlineRuns(c.tokens))),
        });
        break;
      }
      case 'hr':
        out.push({ t: 'rule' });
        break;
      case 'html': {
        const o: Out = { blocks: out, runs: [], inline: false };
        this.html((tok as Tokens.HTML).text, o, newStyle(), null);
        this.flush(o);
        break;
      }
      default:
        // space, def: nothing to show.
        break;
    }
  }

  /** Spans that stay text (a heading's, a cell's, a footnote's). */
  inlineRuns(tokens: readonly Token[]): Run[] {
    const o: Out = { blocks: [], runs: [], inline: true };
    this.inline(tokens, o, newStyle(), null);
    return trimRuns(o.runs);
  }

  private flush(o: Out): void {
    const runs = trimRuns(o.runs);
    o.runs = [];
    if (runs.some((r) => r.br || r.text.trim())) o.blocks.push({ t: 'para', runs });
  }

  private push(o: Out, text: string, st: Style, link: MdLink | null, extra: Partial<Run> = {}): void {
    if (!text) return;
    const run: Run = { text };
    if (st.b) run.b = true;
    if (st.i) run.i = true;
    if (st.s) run.s = true;
    if (st.code) run.code = true;
    if (link) run.link = link;
    Object.assign(run, extra);
    o.runs.push(run);
  }

  private inline(tokens: readonly Token[], o: Out, outer: Style, link: MdLink | null): void {
    // Inline HTML's tags (`<b>`, `<kbd>`) set what follows them here.
    const st = { ...outer };
    for (const tok of tokens) {
      switch (tok.type) {
        case 'text':
        case 'escape': {
          const t = tok as Tokens.Text;
          if (t.tokens?.length) this.inline(t.tokens, o, st, link);
          else this.push(o, tok.type === 'escape' ? t.text : decodeEntities(t.text), st, link);
          break;
        }
        case 'strong':
          this.inline((tok as Tokens.Strong).tokens, o, { ...st, b: st.b + 1 }, link);
          break;
        case 'em':
          this.inline((tok as Tokens.Em).tokens, o, { ...st, i: st.i + 1 }, link);
          break;
        case 'del':
          this.inline((tok as Tokens.Del).tokens, o, { ...st, s: st.s + 1 }, link);
          break;
        case 'codespan':
          this.push(o, (tok as Tokens.Codespan).text, st, link, { code: true });
          break;
        case 'br':
          o.runs.push({ text: '', br: true });
          break;
        case 'link': {
          const l = tok as Tokens.Link;
          // Inside a link, the outer one is where it goes.
          const to = link ?? resolveLink(l.href, this.from);
          this.inline(l.tokens, o, st, to);
          break;
        }
        case 'image': {
          const im = tok as Tokens.Image;
          this.image(im.href, decodeEntities(im.text), o, st, link);
          break;
        }
        case 'footnoteRef': {
          const label = (tok as Tokens.Generic)['label'] as string;
          let n = this.referred.indexOf(label) + 1;
          if (!n) n = this.referred.push(label);
          this.push(o, `[${n}]`, st, { kind: 'anchor', anchor: `fn-${label}` }, { sup: true });
          break;
        }
        case 'math': {
          const g = tok as Tokens.Generic;
          if (g['display'] && !o.inline) {
            this.flush(o);
            o.blocks.push({ t: 'math', tex: g['text'] as string });
          } else {
            this.push(o, g['text'] as string, st, link, { math: true });
          }
          break;
        }
        case 'html':
          this.html((tok as Tokens.HTML).text, o, st, link);
          break;
        default: {
          const g = tok as Tokens.Generic;
          if (g.tokens) this.inline(g.tokens, o, st, link);
          else if (typeof g['text'] === 'string') this.push(o, decodeEntities(g['text'] as string), st, link);
        }
      }
    }
  }

  /** A picture: the project's own is a block of its own (where it can be); one on the web is its words. */
  private image(url: string, alt: string, o: Out, st: Style, link: MdLink | null): void {
    const remote = /^[a-z][a-z0-9+.-]*:/i.test(url) || url.startsWith('//');
    if (!remote && !o.inline) {
      const clean = decode(url.replace(/[?#].*$/, ''));
      const path = PICTURE.test(clean) ? joinPath(dirOf(this.from), clean) : null;
      this.flush(o);
      o.blocks.push({ t: 'image', path: path || null, url, alt: alt.trim(), link });
      return;
    }
    this.push(o, alt.trim() || 'picture', st, link ?? resolveLink(url, this.from));
  }

  /** HTML: its words, with what its tags say about them (changing `st`); everything else in it left out. */
  private html(html: string, o: Out, st: Style, link: MdLink | null): void {
    let rest = html;
    while (rest) {
      if (rest.startsWith('<!--')) {
        const end = rest.indexOf('-->');
        rest = end < 0 ? '' : rest.slice(end + 3);
        continue;
      }
      const tag = /^<(\/?)([a-z][a-z0-9-]*)([^>]*)>/i.exec(rest);
      if (tag) {
        rest = rest.slice(tag[0].length);
        const closing = tag[1] === '/';
        const name = tag[2]!.toLowerCase();
        const count = (k: keyof Style) => (st[k] = Math.max(0, st[k] + (closing ? -1 : 1)));
        if (name === 'b' || name === 'strong') count('b');
        else if (name === 'i' || name === 'em') count('i');
        else if (name === 's' || name === 'del' || name === 'strike') count('s');
        else if (name === 'code' || name === 'kbd' || name === 'tt') count('code');
        else if (name === 'img' && !closing) {
          const src = attr(tag[3]!, 'src');
          if (src) this.image(src, attr(tag[3]!, 'alt') ?? '', o, st, link);
        } else if (BREAKING.has(name)) {
          const last = o.runs[o.runs.length - 1];
          if (last && !last.br) {
            last.text = last.text.replace(/ +$/, '');
            o.runs.push({ text: '', br: true });
          }
        }
        continue;
      }
      const next = rest.indexOf('<', 1);
      const words = decodeEntities(next < 0 ? rest : rest.slice(0, next));
      rest = next < 0 ? '' : rest.slice(next);
      const last = o.runs[o.runs.length - 1];
      const atStart = !last || last.br || /\s$/.test(last.text);
      let text = words.replace(/\s+/g, ' ');
      if (atStart) text = text.replace(/^ /, '');
      this.push(o, text, st, link);
    }
  }

  /** The footnotes referred to, in order (a note may refer to more). */
  footnotes(): Footnote[] {
    const out: Footnote[] = [];
    for (let i = 0; i < this.referred.length; i++) {
      const label = this.referred[i]!;
      const runs: Run[] = [];
      for (const b of this.blocks(doc.lexer(this.defs.get(label) ?? ''))) {
        if (b.t !== 'para') continue;
        if (runs.length) runs.push({ text: '', br: true });
        runs.push(...b.runs);
      }
      out.push({ number: i + 1, label, anchor: `fn-${label}`, runs });
    }
    return out;
  }
}

function newStyle(): Style {
  return { b: 0, i: 0, s: 0, code: 0 };
}

/** Without line breaks and spaces at either end. */
function trimRuns(runs: Run[]): Run[] {
  const out = [...runs];
  while (out.length && (out[0]!.br || !out[0]!.text.trim())) out.shift();
  while (out.length && (out[out.length - 1]!.br || !out[out.length - 1]!.text.trim())) out.pop();
  if (out.length) {
    const first = out[0]!;
    if (!first.code) out[0] = { ...first, text: first.text.replace(/^\s+/, '') };
    const last = out[out.length - 1]!;
    if (!last.code) out[out.length - 1] = { ...last, text: last.text.replace(/\s+$/, '') };
  }
  return out;
}

/** Gives every heading its anchor (repeats get `-1`, `-2`, as on GitHub), footnotes' taken first. */
function anchor(blocks: MdBlock[], used: Set<string>): void {
  for (const b of blocks) {
    if (b.t === 'heading') {
      const base = slug(plain(b.runs));
      let name = base;
      for (let n = 1; used.has(name); n++) name = `${base}-${n}`;
      used.add(name);
      b.anchor = name;
    } else if (b.t === 'quote') anchor(b.blocks, used);
    else if (b.t === 'list') for (const it of b.items) anchor(it.blocks, used);
  }
}

/** The blocks of Markdown file `path` (from the project's folder), whose text is `text`. */
export function parseDoc(text: string, path: string): MdBlock[] {
  let body = (text ?? '').replace(/\r\n?/g, '\n');
  const blocks: MdBlock[] = [];
  const front = FRONT.exec(body);
  if (front) {
    blocks.push({ t: 'code', lang: 'yaml', code: front[1]! });
    body = body.slice(front[0].length);
  }
  const { text: rest, defs } = takeFootnotes(body);
  const reader = new Reader(path, defs);
  const before = defined;
  defined = defs;
  try {
    blocks.push(...reader.blocks(doc.lexer(rest)));
    const notes = reader.footnotes();
    if (notes.length) blocks.push({ t: 'footnotes', items: notes });
  } finally {
    defined = before;
  }
  const used = new Set<string>();
  for (const b of blocks) if (b.t === 'footnotes') for (const n of b.items) used.add(n.anchor);
  anchor(blocks, used);
  return blocks;
}

/** The code blocks of a document (diagrams' sources not counted), in order. */
export function codeBlocks(blocks: readonly MdBlock[]): { lang: string; code: string }[] {
  const out: { lang: string; code: string }[] = [];
  const walk = (bs: readonly MdBlock[]) => {
    for (const b of bs) {
      if (b.t === 'code') out.push({ lang: b.lang, code: b.code });
      else if (b.t === 'quote') walk(b.blocks);
      else if (b.t === 'list') for (const it of b.items) walk(it.blocks);
    }
  };
  walk(blocks);
  return out;
}
