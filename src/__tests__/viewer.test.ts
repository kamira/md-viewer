// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createShell, type Shell } from '../ui/shell';
import { Viewer, type DocumentPayload, type Settings } from '../viewer';

const mermaid = vi.hoisted(() => ({ themes: [] as unknown[] }));
vi.mock('mermaid', () => ({
  default: {
    initialize: (config: { theme: string }) => mermaid.themes.push(config.theme),
    render: async () => ({ svg: '<svg></svg>' }),
  },
}));

const box = (lang: string, id?: string) =>
  `<div class="diagram" data-lang="${lang}"${id ? ` data-id="${id}"` : ''} data-state="pending"><pre class="diagram-src">x</pre></div>`;

function payload(path: string, version: number, extra: Partial<DocumentPayload> = {}): DocumentPayload {
  return {
    path,
    title: path.split('\\').pop()!,
    html: `<h1 id="top">${path}</h1>`,
    toc: [{ level: 1, text: path, id: 'top' }],
    version,
    frontendDiagrams: 0,
    backendDiagrams: 0,
    wordCount: 1284,
    ...extra,
  };
}

interface Open {
  path: string;
  version: number;
  done(extra?: Partial<DocumentPayload>): Promise<void>;
  fail(message: string): Promise<void>;
}

const settle = async () => {
  for (let i = 0; i < 5; i++) await new Promise((r) => setTimeout(r, 0));
};

const last = <T>(list: T[]) => list[list.length - 1];

let shell: Shell;
let viewer: Viewer;
let opens: Open[];
let calls: [string, Record<string, unknown> | undefined][];
let replies: Record<string, (args: any) => unknown>;
let urls: string[];
let titles: string[];
let settings: Settings;

beforeEach(async () => {
  mermaid.themes.length = 0;
  opens = [];
  calls = [];
  urls = [];
  titles = [];
  settings = { theme: 'system', toc_width: 260, toc_visible: true, recent_files: ['D:\\d\\recent.md'] };
  replies = { get_settings: () => settings, initial_path: () => null };
  const root = document.createElement('div');
  document.body.replaceChildren(root);
  shell = createShell(root);
  let versions = 0;
  viewer = new Viewer(shell, {
    invoke: (async (cmd: string, args?: Record<string, unknown>) => {
      calls.push([cmd, args]);
      if (cmd !== 'open_document') return replies[cmd]?.(args);
      const version = ++versions;
      return new Promise((resolve, reject) => {
        opens.push({
          path: args!.path as string,
          version,
          done: async (extra) => {
            resolve(payload(args!.path as string, version, extra));
            await settle();
          },
          fail: async (message) => {
            reject(message);
            await settle();
          },
        });
      });
    }) as never,
    openUrl: async (url) => void urls.push(url),
    pickFile: async () => 'D:\\d\\picked.md',
    setTitle: (title) => titles.push(title),
    prefersDark: () => false,
    now: () => new Date(2026, 11, 14, 14, 32),
  });
  await viewer.start();
});

const A = 'D:\\d\\a.md';
const B = 'D:\\d\\b.md';
const shown = () => shell.document.querySelector('h1')?.textContent;
const called = (cmd: string) => calls.filter(([c]) => c === cmd).map(([, args]) => args);

async function show(path: string, extra?: Partial<DocumentPayload>) {
  void viewer.open(path);
  await last(opens).done(extra);
}

describe('start', () => {
  it('shows the empty screen with the recent files and applies the settings', async () => {
    expect(shell.empty.hidden).toBe(false);
    expect(shell.empty.textContent).toContain('拖放 .md 檔到這裡，或按 Ctrl+O 開啟');
    expect(shell.root.style.getPropertyValue('--toc-width')).toBe('260px');
    expect(document.documentElement.dataset.theme).toBe('light');
    shell.empty.querySelector<HTMLElement>('button')!.click();
    expect(opens[0].path).toBe('D:\\d\\recent.md');
    await opens[0].done();
    expect(shell.empty.hidden).toBe(true);
  });

  it('opens the path the window was started with', async () => {
    replies.initial_path = () => A;
    const started = viewer.start();
    await settle();
    await opens[0].done();
    await started;
    expect(shown()).toBe(A);
  });
});

describe('page', () => {
  it('shows the document, its title, contents and word count', async () => {
    await show(A);
    expect(shown()).toBe(A);
    expect(last(titles)).toBe('a.md — D:\\d');
    expect(shell.tocList.textContent).toBe(A);
    expect(shell.statusWords.textContent).toBe(`${(1284).toLocaleString()} 字`);
    expect(shell.statusDiagrams.textContent).toBe('');
  });

  it('keeps the old page when an open fails', async () => {
    await show(A);
    void viewer.open(B);
    await last(opens).fail('無法以 UTF-8 讀取此檔案');
    expect(shown()).toBe(A);
    expect(shell.toast.textContent).toContain('無法以 UTF-8 讀取此檔案');
    expect(shell.back.disabled).toBe(true);
  });

  it('counts finished diagrams: done, failed and skipped, not those waiting or asking', async () => {
    await show(A, { html: box('d2', 'dg-0') + box('tikz', 'dg-1') + box('tikz', 'dg-2'), backendDiagrams: 3 });
    expect(shell.statusDiagrams.textContent).toBe('圖表 0/3 完成');
    viewer.onDiagramReady({ version: 1, id: 'dg-0', svg: '<svg></svg>' });
    viewer.onDiagramReady({ version: 1, id: 'dg-1', error: { type: 'consentRequired' } });
    viewer.onDiagramReady({ version: 1, id: 'dg-2', error: { type: 'consentRequired' } });
    await settle();
    expect(shell.statusDiagrams.textContent).toBe('圖表 1/3 完成');
    shell.document.querySelector<HTMLElement>('.diagram-no')!.click();
    await settle();
    expect(shell.statusDiagrams.textContent).toBe('圖表 3/3 完成');
  });

  it('holds a diagram that arrives before its page and drops one for an older page', async () => {
    void viewer.open(A);
    viewer.onDiagramReady({ version: 1, id: 'dg-0', svg: '<svg id="new"></svg>' });
    await opens[0].done({ html: box('d2', 'dg-0'), backendDiagrams: 1 });
    expect(shell.document.querySelector('#new')).not.toBeNull();
    await show(B, { html: box('d2', 'dg-0'), backendDiagrams: 1 });
    viewer.onDiagramReady({ version: 1, id: 'dg-0', svg: '<svg id="old"></svg>' });
    expect(shell.document.querySelector('#old')).toBeNull();
  });
});

describe('automatic refresh', () => {
  it('reloads the same document, keeps the scroll position and says when', async () => {
    await show(A);
    shell.content.scrollTop = 300;
    viewer.onDocumentChanged(A);
    await last(opens).done({ html: '<h1>new</h1>' });
    expect(shown()).toBe('new');
    expect(shell.content.scrollTop).toBe(300);
    expect(shell.statusRefresh.textContent).toBe('已於 14:32 自動重新整理');
    expect(shell.back.disabled).toBe(true);
  });

  it('does not clobber a navigation in flight', async () => {
    await show(A);
    void viewer.open(B);
    viewer.onDocumentChanged(A);
    expect(opens.length).toBe(2);
    await opens[1].done();
    expect(shown()).toBe(B);
  });

  it('reloads the old document after all if that navigation fails', async () => {
    await show(A);
    void viewer.open(B);
    viewer.onDocumentChanged(A);
    await opens[1].fail('x');
    expect(opens[2].path).toBe(A);
  });

  it('lets only the latest request win', async () => {
    void viewer.open(A);
    void viewer.open(B);
    await opens[1].done();
    await opens[0].done();
    expect(shown()).toBe(B);
  });

  it('reads again a document that changed while being loaded', async () => {
    void viewer.open(A);
    viewer.onDocumentChanged(A);
    expect(opens.length).toBe(2);
    await opens[0].done({ html: '<h1>stale</h1>' });
    expect(shown()).toBeUndefined();
    await opens[1].done();
    expect(shown()).toBe(A);
    expect(shell.back.disabled).toBe(true);
  });

  it('ignores a document that is no longer shown', async () => {
    await show(A);
    await show(B);
    viewer.onDocumentChanged(A);
    expect(opens.length).toBe(2);
  });
});

describe('history', () => {
  it('goes back to where the reader was, and forward again', async () => {
    await show(A);
    shell.content.scrollTop = 150;
    await show(B);
    expect(shell.back.disabled).toBe(false);
    shell.content.scrollTop = 40;
    shell.back.click();
    await last(opens).done();
    expect(shown()).toBe(A);
    expect(shell.content.scrollTop).toBe(150);
    shell.forward.click();
    await last(opens).done();
    expect(shown()).toBe(B);
    expect(shell.content.scrollTop).toBe(40);
  });

  it('keeps the page on screen in the history when another open overtakes going back', async () => {
    await show(A);
    await show(B);
    shell.back.click();
    await show('D:\\d\\c.md');
    shell.back.click();
    expect(last(opens).path).toBe(B);
  });

  it('stays in place when going back fails', async () => {
    await show(A);
    await show(B);
    shell.back.click();
    await last(opens).fail('x');
    expect(shell.back.disabled).toBe(false);
    expect(shell.forward.disabled).toBe(true);
  });
});

describe('links', () => {
  beforeEach(async () => {
    await show(A);
  });

  it('opens web links outside', async () => {
    await viewer.followLink('https://example.com/x');
    await viewer.followLink('//example.com/y');
    expect(urls).toEqual(['https://example.com/x', 'https://example.com/y']);
    expect(called('resolve_link')).toEqual([]);
  });

  it('follows a markdown link to its heading', async () => {
    replies.resolve_link = () => ({ type: 'markdown', path: B, fragment: 'sec' });
    const scrolled: Element[] = [];
    Element.prototype.scrollIntoView = function () {
      scrolled.push(this);
    };
    void viewer.followLink('b.md#sec');
    await settle();
    expect(called('resolve_link')).toEqual([{ from: A, href: 'b.md#sec' }]);
    await last(opens).done({ html: '<h2 id="sec">s</h2>' });
    expect(last(scrolled)?.id).toBe('sec');
  });

  it('scrolls to a heading of this page, percent-encoded or not', async () => {
    const scrolled: Element[] = [];
    Element.prototype.scrollIntoView = function () {
      scrolled.push(this);
    };
    shell.document.innerHTML = '<h2 id="安裝">s</h2>';
    await viewer.followLink('#%E5%AE%89%E8%A3%9D');
    expect(scrolled.map((e) => e.id)).toEqual(['安裝']);
  });

  it('leaves it to the backend to open another file, and says when it only showed it', async () => {
    let how = 'opened';
    replies.open_file = () => how;
    replies.resolve_link = () => ({ type: 'other', path: 'D:\\d\\x.pdf' });
    await viewer.followLink('x.pdf');
    expect(called('open_file')).toEqual([{ path: 'D:\\d\\x.pdf' }]);
    expect(shell.statusRefresh.textContent).toBe('');
    how = 'revealed';
    replies.resolve_link = () => ({ type: 'other', path: 'D:\\d\\LICENSE' });
    await viewer.followLink('LICENSE');
    expect(called('open_file').length).toBe(2);
    expect(shell.statusRefresh.textContent).toBe('已在資料夾中顯示：LICENSE');
  });

  it('shows why a file could not be opened', async () => {
    replies.open_file = () => Promise.reject('不開啟網路上的檔案');
    replies.resolve_link = () => ({ type: 'other', path: 'D:\\d\\x.pdf' });
    await viewer.followLink('x.pdf');
    expect(shell.toast.textContent).toContain('不開啟網路上的檔案');
  });

  it('says what it cannot find', async () => {
    replies.resolve_link = () => ({ type: 'missing', path: 'D:\\d\\gone.md' });
    await viewer.followLink('gone.md');
    expect(shell.toast.textContent).toContain('找不到 D:\\d\\gone.md');
  });
});

describe('TikZ consent', () => {
  it('passes the answer on and shows a failure in place of the waiting boxes', async () => {
    replies.allow_tikz = () => Promise.reject('無法儲存設定：x');
    await show(A, { html: box('tikz', 'dg-0') + box('d2', 'dg-1'), backendDiagrams: 2 });
    viewer.onDiagramReady({ version: 1, id: 'dg-0', error: { type: 'consentRequired' } });
    shell.document.querySelector<HTMLElement>('.diagram-always')!.click();
    await settle();
    expect(called('allow_tikz')).toEqual([{ path: A, version: 1, always: true }]);
    const [tikz, d2] = shell.document.querySelectorAll<HTMLElement>('.diagram');
    expect(tikz.dataset.state).toBe('error');
    expect(tikz.textContent).toContain('無法儲存設定：x');
    expect(d2.dataset.state).toBe('pending');
  });
});

describe('backend and page', () => {
  it('reads the page on screen again when a failed open overtook another', async () => {
    await show(A);
    void viewer.open('D:\\d\\slow.md');
    void viewer.open(B);
    await opens[2].fail('x');
    expect(opens[3].path).toBe(A);
    shell.content.scrollTop = 70;
    await opens[3].done();
    await opens[1].done();
    expect(shown()).toBe(A);
    expect(shell.content.scrollTop).toBe(70);
    expect(shell.back.disabled).toBe(true);
  });

  it('does not read again after a failure that overtook nothing, or twice', async () => {
    await show(A);
    void viewer.open(B);
    await last(opens).fail('x');
    expect(opens.length).toBe(2);
    void viewer.open(B);
    void viewer.open(B);
    await last(opens).fail('x');
    await last(opens).fail('gone');
    expect(opens.length).toBe(5);
  });
});

describe('theme', () => {
  it('cycles system, light, dark, saves it and draws the diagrams again', async () => {
    await show(A, { html: box('mermaid'), frontendDiagrams: 1 });
    await vi.waitFor(() => expect(mermaid.themes).toEqual(['default']));
    shell.themeButton.click();
    await settle();
    expect(mermaid.themes).toEqual(['default']);
    shell.themeButton.click();
    await vi.waitFor(() => expect(mermaid.themes).toEqual(['default', 'dark']));
    expect(document.documentElement.dataset.theme).toBe('dark');
    shell.themeButton.click();
    await settle();
    expect(called('update_ui_settings')).toEqual([{ theme: 'light' }, { theme: 'dark' }, { theme: 'system' }]);
  });
});

describe('input', () => {
  const press = (init: KeyboardEventInit) => {
    const event = new KeyboardEvent('keydown', { cancelable: true, ...init });
    viewer.handleKey(event);
    return event.defaultPrevented;
  };

  it('opens a picked file with Ctrl+O', async () => {
    expect(press({ key: 'o', ctrlKey: true })).toBe(true);
    await settle();
    expect(opens[0].path).toBe('D:\\d\\picked.md');
  });

  it('reloads with F5 and moves through history with Alt and the side buttons', async () => {
    await show(A);
    await show(B);
    expect(press({ key: 'F5' })).toBe(true);
    await last(opens).done();
    expect(press({ key: 'ArrowLeft', altKey: true })).toBe(true);
    expect(last(opens).path).toBe(A);
    await last(opens).done();
    viewer.handleMouseButton(new MouseEvent('mouseup', { button: 4, cancelable: true }));
    expect(last(opens).path).toBe(B);
  });

  it('keeps the webview from printing or reloading by itself', () => {
    expect(press({ key: 'p', ctrlKey: true })).toBe(true);
    expect(press({ key: 'E', ctrlKey: true, shiftKey: true })).toBe(true);
    expect(press({ key: 'r', ctrlKey: true })).toBe(true);
    expect(press({ key: 'c', ctrlKey: true })).toBe(false);
  });

  it('accepts only a dropped markdown file', () => {
    viewer.openDropped(['D:\\x.txt', 'D:\\y.MARKDOWN']);
    expect(opens.map((o) => o.path)).toEqual(['D:\\y.MARKDOWN']);
    viewer.openDropped(['D:\\x.txt']);
    expect(opens.length).toBe(1);
    expect(shell.toast.textContent).toContain('.md');
  });

  it('saves the contents visibility', () => {
    shell.tocButton.click();
    expect(shell.tocPane.hidden).toBe(true);
    expect(called('update_ui_settings')).toEqual([{ tocVisible: false }]);
  });
});

describe('printing', () => {
  const buttons = () => [shell.printButton.disabled, shell.exportButton.disabled];

  it('offers printing once a document is shown', async () => {
    expect(buttons()).toEqual([true, true]);
    expect(viewer.path).toBeUndefined();
    await show(A);
    expect(buttons()).toEqual([false, false]);
    expect(viewer.path).toBe(A);
  });

  it('is light while printing and draws the diagrams again', async () => {
    settings.theme = 'dark';
    await viewer.start();
    await show(A, { html: box('mermaid'), frontendDiagrams: 1 });
    await vi.waitFor(() => expect(mermaid.themes).toEqual(['dark']));

    viewer.setPrinting(true);
    expect(document.documentElement.dataset.theme).toBe('light');
    // Waiting can begin at once: the old drawing no longer counts.
    expect(shell.document.querySelector('.diagram')!.getAttribute('data-state')).toBe('pending');
    await vi.waitFor(() => expect(mermaid.themes).toEqual(['dark', 'default']));

    viewer.setPrinting(false);
    expect(document.documentElement.dataset.theme).toBe('dark');
    await vi.waitFor(() => expect(mermaid.themes).toEqual(['dark', 'default', 'dark']));
  });

  it('draws nothing again when the page is light already', async () => {
    await show(A, { html: box('mermaid'), frontendDiagrams: 1 });
    await vi.waitFor(() => expect(mermaid.themes).toEqual(['default']));
    viewer.setPrinting(true);
    viewer.setPrinting(false);
    await settle();
    expect(mermaid.themes).toEqual(['default']);
  });
});

describe('contents highlight', () => {
  // A page laid out by hand: where each heading starts, and how far the page can scroll.
  // The last section is short, so its heading cannot reach the top.
  let layout: Record<string, number>;
  let maxScroll: number;
  let scrollTop: number;
  const saved = {
    rect: Element.prototype.getBoundingClientRect,
    scrollIntoView: Element.prototype.scrollIntoView,
  };
  const html = '<h1 id="s0">0</h1><h2 id="s1">1</h2><h2 id="s2">2</h2>';
  const toc = [
    { level: 1, text: '0', id: 's0' },
    { level: 2, text: '1', id: 's1' },
    { level: 2, text: '2', id: 's2' },
  ];
  const active = () => [...shell.tocList.querySelectorAll<HTMLElement>('.toc-item.active')].map((i) => i.dataset.id);
  const scrollTo = (top: number) => {
    shell.content.scrollTop = top;
    shell.content.dispatchEvent(new Event('scroll'));
  };
  /** Something above the headings grows, and the browser keeps the page still (scroll anchoring). */
  const growAbove = async (by: number) => {
    for (const id of ['s1', 's2']) layout[id] += by;
    maxScroll += by;
    scrollTo(scrollTop + by);
    await settle();
  };

  beforeEach(() => {
    layout = { s0: 0, s1: 500, s2: 1000 };
    maxScroll = 800;
    scrollTop = 0;
    Object.defineProperty(shell.content, 'scrollTop', {
      configurable: true,
      get: () => scrollTop,
      set: (value: number) => void (scrollTop = Math.max(0, Math.min(value, maxScroll))),
    });
    Element.prototype.getBoundingClientRect = function () {
      const top = this.id in layout ? layout[this.id] - scrollTop : 0;
      return { top, bottom: top, left: 0, right: 0, width: 0, height: 0, x: 0, y: top } as DOMRect;
    };
    Element.prototype.scrollIntoView = function () {
      shell.content.scrollTop = layout[this.id];
    };
  });

  afterEach(() => {
    Element.prototype.getBoundingClientRect = saved.rect;
    Element.prototype.scrollIntoView = saved.scrollIntoView;
  });

  const item = (id: string) => shell.tocList.querySelector<HTMLElement>(`.toc-item[data-id="${id}"]`)!;

  it('follows the scroll position', async () => {
    await show(A, { html, toc });
    scrollTo(600);
    expect(active()).toEqual(['s1']);
  });

  it('marks a section jumped to from the contents, even one whose heading cannot reach the top', async () => {
    await show(A, { html, toc });
    item('s2').click();
    expect(scrollTop).toBe(800);
    expect(active()).toEqual(['s2']);
    scrollTo(800); // The scroll event of the jump itself.
    expect(active()).toEqual(['s2']);
  });

  it('keeps it while diagrams draw in above it', async () => {
    await show(A, { html, toc });
    item('s2').click();
    await growAbove(300);
    expect(active()).toEqual(['s2']);
  });

  it('keeps it for a heading a link opened the page at', async () => {
    await show(A);
    replies.resolve_link = () => ({ type: 'markdown', path: B, fragment: 's2' });
    void viewer.followLink('b.md#s2');
    await settle();
    await last(opens).done({ html, toc });
    expect(active()).toEqual(['s2']);
    await growAbove(300);
    expect(active()).toEqual(['s2']);
  });

  it('lets go of it once the reader scrolls, even back to the same place', async () => {
    await show(A, { html, toc });
    item('s2').click();
    scrollTo(300);
    expect(active()).toEqual(['s0']);
    scrollTo(800); // End.
    expect(active()).toEqual(['s1']);
  });
});
