import { type MdBlock, codeBlocks, isMarkdown, parseDoc, plain, resolveLink, slug } from './md-doc';

function only<T extends MdBlock['t']>(blocks: MdBlock[], t: T): Extract<MdBlock, { t: T }>[] {
  return blocks.filter((b): b is Extract<MdBlock, { t: T }> => b.t === t);
}

describe('parseDoc', () => {
  it('knows Markdown files by name', () => {
    for (const p of ['README.md', 'a/b.markdown', 'x.MDOWN', 'y.mkd', 'z.mdx']) expect(isMarkdown(p)).toBe(true);
    expect(isMarkdown('main.rs')).toBe(false);
  });

  it('gives headings GitHub anchors, repeats numbered', () => {
    expect(slug('Quick start!')).toBe('quick-start');
    expect(slug("What's `new` in 2.0?")).toBe('whats-new-in-20');
    expect(slug('Ünïcode & more')).toBe('ünïcode--more');
    const blocks = parseDoc('# Intro\n\nText[^n].\n\n## Usage\n\n## Usage\n\n### Usage\n\n[^n]: A note.\n', 'README.md');
    expect(only(blocks, 'heading').map((h) => h.anchor)).toEqual(['intro', 'usage', 'usage-1', 'usage-2']);
    expect(only(blocks, 'heading')[0]!.level).toBe(1);
  });

  it('sorts links: the web, anchors, the project, and nothing else', () => {
    expect(resolveLink('https://x.org/a', 'README.md')).toEqual({ kind: 'web', href: 'https://x.org/a' });
    expect(resolveLink('#usage', 'README.md')).toEqual({ kind: 'anchor', anchor: 'usage' });
    expect(resolveLink('guide.md#keys', 'docs/a.md')).toEqual({ kind: 'file', path: 'docs/guide.md', anchor: 'keys' });
    expect(resolveLink('../src/main.rs', 'docs/a.md')).toEqual({ kind: 'file', path: 'src/main.rs', anchor: null });
    expect(resolveLink('/Cargo.toml', 'docs/a.md')).toEqual({ kind: 'file', path: 'Cargo.toml', anchor: null });
    expect(resolveLink('a.md#top', 'docs/a.md')).toEqual({ kind: 'anchor', anchor: 'top' });
    expect(resolveLink('my%20notes.md', 'README.md')).toEqual({ kind: 'file', path: 'my notes.md', anchor: null });
    for (const bad of ['javascript:alert(1)', 'JaVaScRiPt:x', 'data:text/html,x', 'file:///etc/passwd', '//evil.org/x', '../../outside.md', 'vbscript:x', 'docs/']) {
      expect(resolveLink(bad, 'docs/a.md')).toBeNull();
    }
    const [p] = only(parseDoc('[ok](https://e.com) [bad](javascript:alert(1)) [file](src/main.rs)', 'README.md'), 'para');
    const links = p!.runs.map((r) => [r.text, r.link?.kind ?? null]);
    expect(links).toContainEqual(['ok', 'web']);
    expect(links).toContainEqual(['bad', null]);
    expect(links).toContainEqual(['file', 'file']);
  });

  it('makes the files own pictures blocks and web ones their words', () => {
    const blocks = parseDoc('Look: ![the logo](../assets/logo.png "Logo") and [![CI](https://ci.example/badge.svg)](https://ci.example)\n\n[![shot](shot.webp)](https://shed.dev)\n\n<p align="center"><img src="banner.svg" alt="Banner" width="600"></p>\n', 'docs/a.md');
    expect(blocks.map((b) => b.t)).toEqual(['para', 'image', 'para', 'image', 'image']);
    expect(blocks[1]).toEqual({ t: 'image', path: 'assets/logo.png', url: '../assets/logo.png', alt: 'the logo', link: null });
    const after = blocks[2] as Extract<MdBlock, { t: 'para' }>;
    expect(plain(after.runs)).toBe('and CI');
    expect(after.runs.find((r) => r.text === 'CI')!.link).toEqual({ kind: 'web', href: 'https://ci.example' });
    expect(blocks[3]).toEqual({ t: 'image', path: 'docs/shot.webp', url: 'shot.webp', alt: 'shot', link: { kind: 'web', href: 'https://shed.dev' } });
    expect(blocks[4]).toMatchObject({ t: 'image', path: 'docs/banner.svg', alt: 'Banner' });
    // Outside the project, or not a picture by its name: no path to read.
    expect(parseDoc('![x](../../up.png)', 'docs/a.md')[0]).toMatchObject({ t: 'image', path: null });
    expect(parseDoc('![x](notes.txt)', 'a.md')[0]).toMatchObject({ t: 'image', path: null });
  });

  it('reads GitHub alerts and front matter', () => {
    const blocks = parseDoc('---\ntitle: Shed\n---\n\n> [!WARNING]\n> Mind the gap.\n\n> plain\n', 'a.md');
    expect(blocks[0]).toEqual({ t: 'code', lang: 'yaml', code: 'title: Shed' });
    expect(blocks[1]).toMatchObject({ t: 'quote', alert: 'warning' });
    const q = blocks[1] as Extract<MdBlock, { t: 'quote' }>;
    expect(plain((q.blocks[0] as Extract<MdBlock, { t: 'para' }>).runs)).toBe('Mind the gap.');
    expect(blocks[2]).toMatchObject({ t: 'quote', alert: null });
  });

  it('puts footnotes at the end, numbered as referred to', () => {
    const blocks = parseDoc('One[^b] and two[^a], again[^b].\n\n[^a]: First *note*.\n[^b]: Second.\n\n[^c]: Never used.\n\nEnd.\n\n```\n[^a]: not a note\n```\n', 'a.md');
    const p = blocks[0] as Extract<MdBlock, { t: 'para' }>;
    expect(plain(p.runs)).toBe('One[1] and two[2], again[1].');
    expect(p.runs.filter((r) => r.link).map((r) => r.link)).toEqual([
      { kind: 'anchor', anchor: 'fn-b' },
      { kind: 'anchor', anchor: 'fn-a' },
      { kind: 'anchor', anchor: 'fn-b' },
    ]);
    expect(plain((blocks[1] as Extract<MdBlock, { t: 'para' }>).runs)).toBe('End.');
    expect(blocks[2]).toEqual({ t: 'code', lang: '', code: '[^a]: not a note' });
    const [notes] = only(blocks, 'footnotes');
    expect(notes!.items.map((n) => [n.number, n.label, plain(n.runs)])).toEqual([
      [1, 'b', 'Second.'],
      [2, 'a', 'First note.'],
    ]);
    expect(notes!.items[1]!.runs.find((r) => r.text === 'note')!.i).toBe(true);
  });

  it('has lists, tables, code, diagrams and math', () => {
    const md = [
      '- [x] done',
      '- [ ] todo',
      '  1. nested',
      '',
      '3. three',
      '4. four',
      '',
      '| a | b | c |',
      '|:--|:-:|--:|',
      '| 1 | **2** | 3 |',
      '',
      '```rust',
      'fn main() {}',
      '```',
      '',
      '```mermaid',
      'flowchart LR',
      '  A-->B',
      '```',
      '',
      '```graphviz',
      'digraph { a }',
      '```',
      '',
      '$$',
      'E = mc^2',
      '$$',
      '',
      'Inline $x^2$ here, costs $5 and $6.',
    ].join('\n');
    const blocks = parseDoc(md, 'a.md');
    const [tasks, ordered] = only(blocks, 'list');
    expect(tasks!.items.map((i) => i.task)).toEqual([true, false]);
    expect(only(tasks!.items[1]!.blocks, 'list')[0]).toMatchObject({ ordered: true, start: 1 });
    expect(ordered).toMatchObject({ ordered: true, start: 3 });
    const [table] = only(blocks, 'table');
    expect(table!.align).toEqual(['left', 'center', 'right']);
    expect(table!.rows[0]![1]![0]).toMatchObject({ text: '2', b: true });
    expect(only(blocks, 'code')).toEqual([{ t: 'code', lang: 'rust', code: 'fn main() {}' }]);
    expect(only(blocks, 'diagram')).toEqual([
      { t: 'diagram', kind: 'mermaid', source: 'flowchart LR\n  A-->B' },
      { t: 'diagram', kind: 'dot', source: 'digraph { a }' },
    ]);
    expect(only(blocks, 'math')).toEqual([{ t: 'math', tex: 'E = mc^2' }]);
    const last = blocks[blocks.length - 1] as Extract<MdBlock, { t: 'para' }>;
    expect(plain(last.runs)).toBe('Inline x^2 here, costs $5 and $6.');
    expect(last.runs.find((r) => r.math)!.text).toBe('x^2');
    expect(codeBlocks(blocks)).toEqual([{ lang: 'rust', code: 'fn main() {}' }]);
  });

  it('shows HTML as the words it holds', () => {
    const blocks = parseDoc('<!-- a comment -->\n\n<details>\n<summary>More &amp; less</summary>\n\nHidden *text*.\n\n</details>\n\nPress <kbd>Ctrl</kbd>+<kbd>C</kbd><br>to copy &lt;3 <b>now</b> <script>alert(1)</script>\n', 'a.md');
    const paras = only(blocks, 'para').map((p) => p.runs);
    expect(paras.map(plain)).toEqual(['More & less', 'Hidden text.', 'Press Ctrl+C\nto copy <3 now alert(1)']);
    const press = paras[2]!;
    expect(press.filter((r) => r.code).map((r) => r.text)).toEqual(['Ctrl', 'C']);
    expect(press.find((r) => r.text === 'now')!.b).toBe(true);
    for (const md of ['<', '<img', '<img src=>', 'a <b c', '<div>ünï<b>cöde</div>', '&#xZZ; &#99999999; &', '<!-- open', '<details><summary>x']) {
      expect(() => parseDoc(md, 'a.md')).not.toThrow();
    }
  });
});
