// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { setLanguage } from '../i18n';
import {
  applyBackendResult,
  bufferBackendResult,
  flushBuffered,
  hooks,
  loaders,
  pendingCount,
  redrawFrontendDiagrams,
  relabelDiagrams,
  renderFrontendDiagrams,
  renderMath,
  type BackendResult,
  type DiagramError,
  type Renderer,
} from '../diagrams';

// Vega asks for a canvas while being imported; jsdom has none and says so.
vi.hoisted(() => {
  HTMLCanvasElement.prototype.getContext = () => null;
});

const seen = vi.hoisted(() => ({
  mathLoads: 0,
  embed: [] as unknown[][],
  mermaidConfig: [] as Record<string, unknown>[],
}));

vi.mock('../renderers/math', async (original) => {
  seen.mathLoads++;
  return await original();
});
vi.mock('vega-embed', () => ({
  default: async (...args: unknown[]) => {
    seen.embed.push(args);
  },
}));
vi.mock('mermaid', () => ({
  default: {
    initialize: (config: Record<string, unknown>) => seen.mermaidConfig.push(config),
    render: async (id: string, src: string) => ({ svg: `<svg id="${id}"><text>${src}</text></svg>` }),
  },
}));

/** A placeholder as `render.rs` emits it. */
function box(lang: string, source: string, id?: string): string {
  const attr = id === undefined ? '' : ` data-id="${id}"`;
  return `<div class="diagram" data-lang="${lang}"${attr} data-state="pending"><pre class="diagram-src">${source}</pre></div>`;
}

function page(...html: string[]): HTMLElement {
  const root = document.createElement('main');
  root.innerHTML = html.join('');
  document.body.replaceChildren(root);
  return root;
}

const diagrams = (root: HTMLElement) => [...root.querySelectorAll<HTMLElement>('.diagram')];
const first = (root: HTMLElement) => diagrams(root)[0];

/** A payload as serde writes it: the absent half is `null`. */
function ready(id: string, result: string | DiagramError, version = 1): BackendResult {
  return typeof result === 'string'
    ? { version, id, svg: result, error: null }
    : { version, id, svg: null, error: result };
}

function fakes(render: Renderer) {
  const used: string[] = [];
  const fake: typeof loaders = {};
  for (const lang of Object.keys(loaders)) {
    fake[lang] = async () => {
      used.push(lang);
      return render;
    };
  }
  return { fake, used };
}

const draw: Renderer = async (_src, el) => {
  el.innerHTML = '<svg/>';
};

beforeEach(() => {
  hooks.onConsent = undefined;
  hooks.onOpenSettings = undefined;
});

describe('frontend diagrams', () => {
  it('renders frontend placeholders via loader', async () => {
    const root = page(box('mermaid', 'graph TD; A--&gt;B'));
    const calls: [string, string][] = [];
    const { fake } = fakes(async (src, el, theme) => {
      calls.push([src, theme]);
      await draw(src, el, theme);
    });
    await renderFrontendDiagrams(root, 'dark', fake);
    expect(calls).toEqual([['graph TD; A-->B', 'dark']]);
    expect(first(root).dataset.state).toBe('done');
    expect(first(root).querySelector('svg')).not.toBeNull();
    expect(first(root).textContent).not.toContain('繪製中');
  });

  it('labels every pending placeholder while drawing', async () => {
    const root = page(box('vega-lite', '{}'), box('puml', 'a', 'dg-0'));
    let finish!: () => void;
    const { fake } = fakes(() => new Promise<void>((resolve) => (finish = resolve)));
    const drawing = renderFrontendDiagrams(root, 'light', fake);
    expect(diagrams(root)[0].textContent).toContain('Vega-Lite 圖繪製中…');
    expect(diagrams(root)[1].textContent).toContain('PlantUML 圖繪製中…');
    expect(pendingCount(root)).toBe(2);
    await vi.waitFor(() => expect(finish).toBeDefined());
    finish();
    await drawing;
    expect(pendingCount(root)).toBe(1);
  });

  it('shows failed box when renderer throws', async () => {
    const root = page(box('mermaid', 'nonsense &lt;x&gt;'));
    const { fake } = fakes(async (_src, el) => {
      el.innerHTML = '<svg class="half"/>';
      throw new Error('Parse error on line 1');
    });
    await renderFrontendDiagrams(root, 'light', fake);
    const el = first(root);
    expect(el.dataset.state).toBe('error');
    expect(el.textContent).toContain('Mermaid 圖繪製失敗');
    expect(el.textContent).toContain('Parse error on line 1');
    expect(el.querySelector('.half')).toBeNull();
    expect(el.querySelector('details > summary')?.textContent).toBe('顯示原始碼');
    expect(el.querySelector('details > pre')?.textContent).toBe('nonsense <x>');
    expect(el.textContent).not.toContain('開啟設定檔');
  });

  it('shows failed box when a library does not load', async () => {
    const root = page(box('dot', 'digraph {}'));
    await renderFrontendDiagrams(root, 'light', {
      ...loaders,
      dot: () => Promise.reject(new Error('chunk missing')),
    });
    expect(first(root).textContent).toContain('GraphViz 圖繪製失敗');
  });

  it('only loads libraries that are used', async () => {
    const root = page(box('mermaid', 'a'), box('mermaid', 'b'), box('tikz', 'c', 'dg-0'));
    const { fake, used } = fakes(draw);
    await renderFrontendDiagrams(root, 'light', fake);
    expect(new Set(used)).toEqual(new Set(['mermaid']));
  });

  it('leaves placeholders it has no library for', async () => {
    const root = page(box('constructor', 'a'), box('d2', 'x', 'dg-0'));
    const { fake, used } = fakes(draw);
    await renderFrontendDiagrams(root, 'light', fake);
    expect(used).toEqual([]);
    expect(pendingCount(root)).toBe(2);
  });
});

describe('backend results', () => {
  it('applies backend svg by id', () => {
    const root = page(box('d2', 'a', 'dg-0'), box('pikchr', 'b', 'dg-1'));
    expect(applyBackendResult(root, 1, ready('dg-1', '<svg class="b"/>'))).toBe(true);
    expect(diagrams(root)[1].dataset.state).toBe('done');
    expect(diagrams(root)[1].querySelector('svg.b')).not.toBeNull();
    expect(diagrams(root)[0].dataset.state).toBe('pending');
  });

  it('ignores diagram-ready from older version', () => {
    const root = page(box('d2', 'a', 'dg-0'));
    expect(applyBackendResult(root, 3, ready('dg-0', '<svg/>', 2))).toBe(false);
    expect(first(root).dataset.state).toBe('pending');
    expect(first(root).querySelector('svg')).toBeNull();
  });

  it('reports an id that is not on the page', () => {
    const root = page(box('d2', 'a', 'dg-0'));
    expect(applyBackendResult(root, 1, ready('dg-9', '<svg/>'))).toBe(false);
  });

  it('reaches the real placeholder behind one faked in raw HTML', () => {
    const root = page(box('d2', 'fake', 'dg-0'), box('d2', 'real', 'dg-0'));
    applyBackendResult(root, 1, ready('dg-0', '<svg/>'));
    expect(pendingCount(root)).toBe(0);
  });

  it('missing tool box shows hint and settings link', async () => {
    const root = page(box('plantuml', 'A -&gt; B', 'dg-0'));
    await renderFrontendDiagrams(root, 'light');
    const opened = vi.fn();
    hooks.onOpenSettings = opened;
    applyBackendResult(root, 1, ready('dg-0', { type: 'missingTool', tool: 'Java' }));
    const el = first(root);
    expect(el.dataset.state).toBe('error');
    expect(el.textContent).toContain('PlantUML 圖無法顯示：找不到 Java');
    expect(el.textContent).toContain('請安裝 Java 並下載 plantuml.jar');
    expect(el.querySelector('details > pre')?.textContent).toBe('A -> B');
    const link = [...el.querySelectorAll('button')].find((b) => b.textContent === '開啟設定檔')!;
    link.click();
    expect(opened).toHaveBeenCalledOnce();
  });

  it('titles failures and timeouts', () => {
    const root = page(box('pikchr', 'a', 'dg-0'), box('tikz', 'b', 'dg-1'));
    applyBackendResult(root, 1, ready('dg-0', { type: 'failed', detail: '<b>bad</b>' }));
    applyBackendResult(root, 1, ready('dg-1', { type: 'timeout', secs: 15 }));
    expect(diagrams(root)[0].textContent).toContain('Pikchr 圖繪製失敗');
    expect(diagrams(root)[0].textContent).toContain('<b>bad</b>');
    expect(diagrams(root)[0].querySelector('b')).toBeNull();
    expect(diagrams(root)[1].textContent).toContain('TikZ 圖繪製逾時（15 秒）');
    expect(root.textContent).not.toContain('開啟設定檔');
  });

  it('says what the backend reports by kind, in words of the interface', () => {
    const root = page(box('d2', 'a', 'dg-0'), box('plantuml', 'b', 'dg-1'));
    applyBackendResult(root, 1, ready('dg-0', { type: 'exitCode', code: 3 }));
    applyBackendResult(root, 1, ready('dg-1', { type: 'refRefused', path: '//server/a' }));
    expect(diagrams(root)[0].textContent).toContain('工具結束碼 3');
    expect(diagrams(root)[1].textContent).toContain('不允許的引用路徑：//server/a');
  });
});

describe('language', () => {
  afterEach(() => setLanguage('zh-TW'));

  it('puts the boxes on screen into the new language: waiting, failed, skipped and asking', async () => {
    const root = page(box('d2', 'a', 'dg-0'), box('plantuml', 'b', 'dg-1'), box('tikz', 'c', 'dg-2'), box('mermaid', 'd'));
    await renderFrontendDiagrams(root, 'light', {});
    applyBackendResult(root, 1, ready('dg-1', { type: 'missingTool', tool: 'Java' }));
    applyBackendResult(root, 1, ready('dg-2', { type: 'consentRequired' }));
    setLanguage('en');
    relabelDiagrams(root);
    const [d2, puml, tikz, mermaid] = diagrams(root);
    expect(d2.textContent).toBe('Drawing D2 diagram…');
    expect(puml.textContent).toContain('PlantUML diagram cannot be shown: Java not found');
    expect(puml.textContent).toContain('Install Java');
    expect(puml.querySelector('details > pre')?.textContent).toBe('b');
    expect(tikz.dataset.state).toBe('consent');
    expect(tikz.textContent).toContain('Run once');
    expect(mermaid.textContent).toBe('Drawing Mermaid diagram…');
    expect(root.textContent).not.toMatch(/[\u4e00-\u9fff]/);
    (tikz.querySelector('.diagram-no') as HTMLElement).click();
    setLanguage('zh-TW');
    relabelDiagrams(root);
    expect(tikz.textContent).toContain('已略過 TikZ 圖');
  });

  it('a relabelled TikZ question leaves the focus where it was', () => {
    const root = page('<button class="elsewhere">x</button>', box('tikz', 'c', 'dg-0'));
    applyBackendResult(root, 1, ready('dg-0', { type: 'consentRequired' }));
    const elsewhere = root.querySelector<HTMLElement>('.elsewhere')!;
    elsewhere.focus();
    setLanguage('en');
    relabelDiagrams(root);
    expect(document.activeElement).toBe(elsewhere);
  });

  it('a relabelled TikZ question keeps the focus on the answer that had it', () => {
    const root = page(box('tikz', 'c', 'dg-0'));
    applyBackendResult(root, 1, ready('dg-0', { type: 'consentRequired' }));
    root.querySelector<HTMLElement>('.diagram-always')!.focus();
    setLanguage('en');
    relabelDiagrams(root);
    expect(document.activeElement?.textContent).toBe('Always allow for this document');
  });
});

describe('results that arrive early', () => {
  it('holds newer versions until their page is shown', () => {
    const buffer: BackendResult[] = [];
    const old = page(box('d2', 'a', 'dg-0'));
    bufferBackendResult(buffer, ready('dg-0', '<svg class="v2"/>', 2));
    bufferBackendResult(buffer, ready('dg-0', '<svg class="v3"/>', 3));
    flushBuffered(old, 1, buffer);
    expect(pendingCount(old)).toBe(1);

    const second = page(box('d2', 'a', 'dg-0'));
    flushBuffered(second, 2, buffer);
    expect(second.querySelector('svg.v2')).not.toBeNull();

    const third = page(box('d2', 'a', 'dg-0'));
    flushBuffered(third, 3, buffer);
    expect(third.querySelector('svg.v3')).not.toBeNull();
  });

  it('drops versions older than the page shown', () => {
    const buffer: BackendResult[] = [];
    bufferBackendResult(buffer, ready('dg-0', '<svg/>', 4));
    flushBuffered(page(box('d2', 'a', 'dg-0')), 5, buffer);
    // Had it been kept, this would apply it.
    const root = page(box('d2', 'a', 'dg-0'));
    flushBuffered(root, 4, buffer);
    expect(pendingCount(root)).toBe(1);
  });

  it('applies a held result only once', () => {
    const buffer: BackendResult[] = [];
    bufferBackendResult(buffer, ready('dg-0', '<svg/>', 6));
    flushBuffered(page(box('d2', 'a', 'dg-0')), 6, buffer);
    const root = page(box('d2', 'a', 'dg-0'));
    flushBuffered(root, 6, buffer);
    expect(pendingCount(root)).toBe(1);
  });

  it("keeps one tab's buffer from dropping another's results", () => {
    const [mine, theirs]: BackendResult[][] = [[], []];
    bufferBackendResult(mine, ready('dg-0', '<svg class="mine"/>', 7));
    bufferBackendResult(theirs, ready('dg-0', '<svg/>', 8));
    // Another tab shows a newer version first.
    flushBuffered(page(box('d2', 'a', 'dg-0')), 8, theirs);
    const root = page(box('d2', 'a', 'dg-0'));
    flushBuffered(root, 7, mine);
    expect(root.querySelector('svg.mine')).not.toBeNull();
  });
});

describe('TikZ consent', () => {
  const ASK = '這份文件含 TikZ。編譯時會執行 TeX，可能讀取檔案或網路路徑。要執行嗎？';
  const consent: DiagramError = { type: 'consentRequired' };
  const two = () => page(box('tikz', '\\draw a;', 'dg-0'), box('tikz', '\\draw b;', 'dg-1'), box('d2', 'x', 'dg-2'));
  const press = (el: HTMLElement, label: string) =>
    [...el.querySelectorAll('button')].find((b) => b.textContent === label)!.click();

  it('asks instead of showing an error, with 不要 focused', () => {
    const root = two();
    applyBackendResult(root, 1, ready('dg-0', consent));
    const el = first(root);
    expect(el.textContent).toContain(ASK);
    expect([...el.querySelectorAll('button')].map((b) => b.textContent)).toEqual([
      '執行一次',
      '這份文件一律允許',
      '不要',
    ]);
    expect(document.activeElement?.textContent).toBe('不要');
    expect(el.textContent).not.toContain('失敗');
    expect(el.dataset.state).toBe('consent');
    expect(pendingCount(root)).toBe(2);
  });

  it('keeps the focus on the first box', () => {
    const root = two();
    applyBackendResult(root, 1, ready('dg-0', consent));
    applyBackendResult(root, 1, ready('dg-1', consent));
    expect(first(root).contains(document.activeElement)).toBe(true);
  });

  it.each([
    ['執行一次', false],
    ['這份文件一律允許', true],
  ])('%s allows every TikZ box at once', (label, always) => {
    const root = two();
    const allowed = vi.fn();
    hooks.onConsent = allowed;
    applyBackendResult(root, 1, ready('dg-0', consent));
    press(first(root), label);
    expect(allowed).toHaveBeenCalledExactlyOnceWith(root, always);
    expect(first(root).textContent).toContain('TikZ 圖繪製中…');
    expect(first(root).querySelector('button')).toBeNull();
    expect(pendingCount(root)).toBe(3);

    // The other box's first answer was still on its way.
    applyBackendResult(root, 1, ready('dg-1', consent));
    expect(diagrams(root)[1].dataset.state).toBe('pending');
    expect(diagrams(root)[1].querySelector('button')).toBeNull();

    applyBackendResult(root, 1, ready('dg-0', '<svg class="a"/>'));
    applyBackendResult(root, 1, ready('dg-1', { type: 'failed', detail: 'no' }));
    expect(first(root).querySelector('svg.a')).not.toBeNull();
    expect(diagrams(root)[1].querySelector('details > pre')?.textContent).toBe('\\draw b;');
  });

  it('不要 collapses every TikZ box to a note', () => {
    const root = two();
    const allowed = vi.fn();
    hooks.onConsent = allowed;
    applyBackendResult(root, 1, ready('dg-0', consent));
    press(first(root), '不要');
    // Also the box whose answer comes after the click.
    applyBackendResult(root, 1, ready('dg-1', consent));
    for (const [i, source] of ['\\draw a;', '\\draw b;'].entries()) {
      const el = diagrams(root)[i];
      expect(el.textContent).toContain('已略過 TikZ 圖');
      expect(el.textContent).not.toContain(ASK);
      expect(el.querySelector('details > pre')?.textContent).toBe(source);
      expect(el.querySelector('button')).toBeNull();
    }
    expect(allowed).not.toHaveBeenCalled();
    expect(pendingCount(root)).toBe(1);
  });

  it('asks again on a new page', () => {
    const root = two();
    applyBackendResult(root, 1, ready('dg-0', consent));
    press(first(root), '不要');
    const next = two();
    applyBackendResult(next, 2, ready('dg-0', consent, 2));
    expect(first(next).textContent).toContain(ASK);
  });

  it('does not replace a drawing with the question', () => {
    const root = two();
    applyBackendResult(root, 1, ready('dg-0', '<svg class="a"/>'));
    applyBackendResult(root, 1, ready('dg-0', consent));
    expect(first(root).querySelector('svg.a')).not.toBeNull();
    expect(first(root).textContent).not.toContain(ASK);
  });
});

describe('math', () => {
  // First, so that nothing has loaded the renderer yet.
  it('does not load katex for a page without math', async () => {
    await renderMath(page('<p>plain</p>'));
    expect(seen.mathLoads).toBe(0);
  });

  it('renders inline, display and fenced math', async () => {
    // The three shapes comrak writes.
    const root = page(
      '<p><span data-math-style="inline">a^2</span> <code data-math-style="inline">b</code></p>',
      '<p><span data-math-style="display">\\sum x</span></p>',
      '<pre><code class="language-math" data-math-style="display">y_1\n</code></pre>',
    );
    await renderMath(root);
    expect(seen.mathLoads).toBe(1);
    expect(root.querySelectorAll('.katex')).toHaveLength(4);
    expect(root.querySelectorAll('.katex-display')).toHaveLength(2);
    expect(root.querySelector('pre, code')).toBeNull();
    expect(root.querySelector('[data-math-style]')).toBeNull();
  });

  it('shows bad TeX in place instead of throwing', async () => {
    const root = page('<span data-math-style="inline">\\nope{</span>', '<span data-math-style="inline">z</span>');
    await renderMath(root);
    expect(root.textContent).toContain('\\nope{');
    expect(root.querySelectorAll('.katex').length).toBeGreaterThan(0);
  });
});

describe('renderers', () => {
  async function run(lang: string, source: string, theme: 'light' | 'dark' = 'light') {
    const el = document.createElement('div');
    await (await loaders[lang]())(source, el, theme);
    return el;
  }

  it('covers every frontend language', () => {
    expect(Object.keys(loaders).sort()).toEqual(['dot', 'graphviz', 'mermaid', 'vega', 'vega-lite', 'wavedrom']);
  });

  it.each(['vega', 'vega-lite'])('%s runs without eval', async (mode) => {
    const { expressionInterpreter } = await import('vega-interpreter');
    seen.embed.length = 0;
    await run(mode, '{"mark":"bar"}', 'dark');
    const [, spec, options] = seen.embed[0];
    expect(spec).toEqual({ mark: 'bar' });
    expect(options).toMatchObject({
      ast: true,
      expr: expressionInterpreter,
      actions: false,
      renderer: 'svg',
      mode,
      theme: 'dark',
    });
  });

  it('gives vega a loader that refuses everything', async () => {
    seen.embed.length = 0;
    await run('vega-lite', '{}');
    const { loader } = seen.embed[0][2] as { loader: Record<string, (uri: string) => Promise<unknown>> };
    for (const method of ['load', 'sanitize', 'http', 'file']) {
      await expect(loader[method]('https://evil.example/')).rejects.toThrow('不支援外部資料');
    }
  });

  it('refuses a vega spec that is not an object', async () => {
    seen.embed.length = 0;
    // vega-embed would fetch a string as a URL.
    await expect(run('vega', '"https://example.com/spec.json"')).rejects.toThrow();
    expect(seen.embed).toEqual([]);
  });

  it('mermaid runs strictly in the page theme', async () => {
    const el = await run('mermaid', 'graph TD', 'dark');
    expect(seen.mermaidConfig[seen.mermaidConfig.length - 1]).toMatchObject({ startOnLoad: false, securityLevel: 'strict', theme: 'dark' });
    expect(el.querySelector('svg')?.textContent).toBe('graph TD');
    await run('mermaid', 'graph TD', 'light');
    expect(seen.mermaidConfig[seen.mermaidConfig.length - 1]).toMatchObject({ theme: 'default' });
  });

  it.each(['dot', 'graphviz'])('%s draws with viz.js', async (lang) => {
    const el = await run(lang, 'digraph { a -> b }');
    expect(el.querySelector('svg')?.textContent).toContain('a');
    await expect(run(lang, 'digraph {')).rejects.toThrow();
  });

  it('wavedrom accepts the relaxed JSON its documents use', async () => {
    const el = await run('wavedrom', "{ signal: [ { name: 'clk', wave: 'p...' }, ] }");
    expect(el.firstElementChild?.shadowRoot?.querySelector('svg')?.textContent).toContain('clk');
    await expect(run('wavedrom', '{ nothing: 1 }')).rejects.toThrow();
  });

  // Paper cannot scroll, and print styles do not reach into the shadow root.
  it('wavedrom drawings shrink to the width of the page', async () => {
    const shadow = (await run('wavedrom', "{ signal: [ { name: 'clk', wave: 'p...' } ] }")).firstElementChild!.shadowRoot!;
    const svg = shadow.querySelector('svg')!;
    expect(svg.style.maxWidth).toBe('100%');
    expect(svg.style.height).toBe('auto');
    expect(svg.getAttribute('viewBox')).toBeTruthy();
  });

  // WaveDrom paints a white sheet behind every drawing; the dark skin's white
  // lines vanish on it.
  it.each(['dark', 'light'] as const)('wavedrom draws on the page background in %s theme', async (theme) => {
    const shadow = (await run('wavedrom', "{ signal: [ { name: 'clk', wave: 'p...' } ] }", theme)).firstElementChild!.shadowRoot!;
    const white = [...shadow.querySelectorAll('rect')].filter((r) => /fill:\s*(white|#fff\b|#ffffff)/i.test(r.getAttribute('style') ?? ''));
    expect(white).toEqual([]);
  });

  // Its skin styles bare `text`, and `<use>` shapes need those rules unchanged.
  it('wavedrom styles stay inside its own drawing', async () => {
    const source = "{ signal: [ { name: ['style', {}, 'body { display: none }'], wave: 'p' } ] }";
    const el = await run('wavedrom', source, 'dark');
    expect(el.querySelector('style')).toBeNull();
    const css = [...el.firstElementChild!.shadowRoot!.querySelectorAll('style')].map((s) => s.textContent).join('');
    expect(css).toContain('text{');
    // Whatever those rules do to the host, it cannot paint outside the box.
    expect(el.style.contain).toBe('paint');
  });

  it('wavedrom labels cannot add links, images or other markup', async () => {
    const url = 'https://evil.example/';
    const labels = [
      ['a', { href: url }, 'link'],
      ['a', { 'xlink:href': url }, 'link'],
      ['img', { src: url }],
      ['form', { action: url }, ['button', {}, 'go']],
      ['foreignObject', {}, ['iframe', { src: url }]],
      ['meta', { 'http-equiv': 'refresh', content: `0;url=${url}` }],
      ['image', { href: url }],
      ['use', { 'xlink:href': `${url}x.svg#a` }],
      ['rect', { onclick: 'go()', fill: `url(${url}p.svg#a)`, width: 1 }],
      ['text', { style: 'fill: URL( //evil.example/p )' }, 'styled'],
      ['style', {}, `@import "${url}a.css";`],
      ['style', {}, 'rect { fill: u\\72l(//evil.example/p) }'],
    ];
    const source = JSON.stringify({ signal: labels.map((name) => ({ name, wave: 'p' })) });
    const el = await run('wavedrom', source);
    const shadow = el.firstElementChild!.shadowRoot!;
    expect(shadow.querySelector('a, img, form, button, foreignObject, iframe, meta, image')).toBeNull();
    expect(shadow.innerHTML).not.toContain('evil');
    expect(shadow.innerHTML).not.toContain('onclick');
  });

  it('wavedrom keeps what its drawings are made of', async () => {
    const source = "{ signal: [ { name: ['tspan', {}, 'a&nbsp;b'], wave: 'p.', node: '.x' }, { wave: '01', node: '.y' } ], edge: ['x~>y e'] }";
    const shadow = (await run('wavedrom', source)).firstElementChild!.shadowRoot!;
    expect(shadow.querySelector('use')!.getAttribute('xlink:href')).toMatch(/^#/);
    expect(shadow.querySelector('marker path')).not.toBeNull();
    expect(shadow.querySelector('style')!.textContent).toContain('text{');
    expect(shadow.textContent).toContain('a\u00a0b');
    expect(shadow.textContent).toContain('e');
  });
});

describe('redrawFrontendDiagrams', () => {
  it('draws the finished and failed frontend boxes again from their source', async () => {
    const root = page(box('mermaid', 'a --> b'), box('dot', 'digraph {}'), box('d2', 'x', 'dg-0'));
    await renderFrontendDiagrams(root, 'light', fakes(draw).fake);
    applyBackendResult(root, 1, ready('dg-0', '<svg id="d2"/>'));
    const seenSources: string[] = [];
    await redrawFrontendDiagrams(
      root,
      'dark',
      fakes(async (src, el, theme) => {
        seenSources.push(`${theme}:${src}`);
        el.innerHTML = '<svg id="again"/>';
      }).fake,
    );
    expect(seenSources.sort()).toEqual(['dark:a --> b', 'dark:digraph {}']);
    expect(diagrams(root).map((d) => d.dataset.state)).toEqual(['done', 'done', 'done']);
    expect(root.querySelectorAll('#again').length).toBe(2);
    expect(root.querySelector('#d2')).not.toBeNull();
  });

  it('lets the newest theme win over a drawing still in flight', async () => {
    const root = page(box('mermaid', 'x'));
    let finishOld!: () => void;
    const old = renderFrontendDiagrams(
      root,
      'light',
      fakes(async (_src, el) => {
        await new Promise<void>((r) => (finishOld = r));
        el.innerHTML = '<svg id="light"/>';
      }).fake,
    );
    await Promise.resolve();
    await redrawFrontendDiagrams(root, 'dark', fakes(async (_src, el) => void (el.innerHTML = '<svg id="dark"/>')).fake);
    finishOld();
    await old;
    expect(root.querySelector('#dark')).not.toBeNull();
    expect(root.querySelector('#light')).toBeNull();
    expect(first(root).dataset.state).toBe('done');
  });
});
