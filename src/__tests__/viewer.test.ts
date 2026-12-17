// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { setLanguage } from '../i18n';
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
  tab: number;
  path: string;
  version: number;
  done(extra?: Partial<DocumentPayload>): Promise<void>;
  fail(message: unknown): Promise<void>;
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
let system: string;
let exited: boolean;

beforeEach(async () => {
  mermaid.themes.length = 0;
  opens = [];
  calls = [];
  urls = [];
  titles = [];
  system = 'zh-TW';
  exited = false;
  settings = { theme: 'system', toc_width: 260, toc_visible: true, recent_files: ['D:\\d\\recent.md'] };
  replies = { get_settings: () => settings, take_open_paths: () => [] };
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
          tab: args!.tab as number,
          path: args!.path as string,
          version,
          done: async (extra) => {
            resolve(payload(args!.path as string, version, extra));
            await settle();
          },
          fail: async (message: unknown) => {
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
    systemLanguage: () => system,
    exit: () => void (exited = true),
    appVersion: async () => '0.2.0',
  });
  await viewer.start();
});

const A = 'D:\\d\\a.md';
const B = 'D:\\d\\b.md';
const C = 'D:\\d\\c.md';
const cur = () => viewer.current!;
const page = () => cur().page;
const scroller = () => cur().scroller;
const shown = () => viewer.current?.page.querySelector('h1')?.textContent;
const called = (cmd: string) => calls.filter(([c]) => c === cmd).map(([, args]) => args);
const tabEls = () => [...shell.tabRow.querySelectorAll<HTMLElement>('.tab')];
const tabNames = () => tabEls().map((el) => el.querySelector('.tab-title')!.textContent);
const tabOf = (name: string) => tabEls().find((el) => el.querySelector('.tab-title')!.textContent === name)!;
const handle = (el: HTMLElement) => el.querySelector<HTMLElement>('[role="tab"]')!;
const selected = () =>
  tabEls()
    .filter((el) => handle(el).getAttribute('aria-selected') === 'true')
    .map((el) => el.querySelector('.tab-title')!.textContent);

async function show(path: string, extra?: Partial<DocumentPayload>) {
  void viewer.open(path);
  await last(opens).done(extra);
}

const press = (init: KeyboardEventInit) => {
  const event = new KeyboardEvent('keydown', { cancelable: true, ...init });
  viewer.handleKey(event);
  return event.defaultPrevented;
};

describe('start', () => {
  it('shows the empty screen with the recent files and applies the settings', async () => {
    expect(shell.empty.hidden).toBe(false);
    expect(shell.tabRow.hidden).toBe(true);
    expect(shell.empty.textContent).toContain('拖放 .md 檔到這裡，或按 Ctrl+O 開啟');
    expect(shell.root.style.getPropertyValue('--toc-width')).toBe('260px');
    expect(document.documentElement.dataset.theme).toBe('light');
    replies.check_recent = () => true;
    shell.empty.querySelector<HTMLElement>('button')!.click();
    await settle();
    expect(opens[0].path).toBe('D:\\d\\recent.md');
    await opens[0].done();
    expect(shell.empty.hidden).toBe(true);
    expect(tabNames()).toEqual(['recent.md']);
  });

  it('does not show the empty screen first when launched with a file', async () => {
    const root = document.createElement('div');
    document.body.replaceChildren(root);
    const fresh = createShell(root);
    const started = new Viewer(fresh, {
      invoke: (async (cmd: string) => (cmd === 'take_open_paths' ? [A] : cmd === 'get_settings' ? settings : new Promise(() => {}))) as never,
      openUrl: async () => {},
      pickFile: async () => null,
      setTitle: () => {},
      prefersDark: () => false,
      now: () => new Date(),
      systemLanguage: () => 'zh-TW',
      exit: () => {},
      appVersion: async () => '0.2.0',
    });
    void started.start();
    await settle();
    expect(fresh.empty.querySelector('.empty-hint')).toBeNull();
    expect(fresh.empty.hidden).toBe(true);
  });

  it('opens a file dropped before the backend forgot the earlier tabs only after it has', async () => {
    const root = document.createElement('div');
    document.body.replaceChildren(root);
    const fresh = createShell(root);
    const order: string[] = [];
    let reset!: () => void;
    const early = new Viewer(fresh, {
      invoke: (async (cmd: string, args?: Record<string, unknown>) => {
        order.push(cmd === 'open_document' ? `open ${args!.path}` : cmd);
        if (cmd === 'get_settings') return settings;
        if (cmd === 'take_open_paths') return [];
        if (cmd === 'reset_tabs') return new Promise<void>((resolve) => (reset = resolve));
        return new Promise(() => {});
      }) as never,
      openUrl: async () => {},
      pickFile: async () => null,
      setTitle: () => {},
      prefersDark: () => false,
      now: () => new Date(),
      systemLanguage: () => 'zh-TW',
      exit: () => {},
      appVersion: async () => '0.2.0',
    });
    early.openDropped([A]);
    void early.openRequested();
    void early.start();
    await settle();
    expect(order).not.toContain(`open ${A}`);
    expect(order).not.toContain('take_open_paths');
    reset();
    await settle();
    expect(order.indexOf(`open ${A}`)).toBeGreaterThan(order.indexOf('reset_tabs'));
    expect(early.tabs.map((t) => t.path)).toEqual([A]);
  });

  it('tells the backend to forget the tabs of an earlier page', async () => {
    expect(called('reset_tabs')).toEqual([undefined]);
  });

  it('opens each path the window was started with as a tab, the last one in front', async () => {
    replies.take_open_paths = () => [A, B];
    const started = viewer.start();
    await settle();
    expect(opens.map((o) => [o.tab, o.path])).toEqual([
      [1, A],
      [2, B],
    ]);
    await opens[0].done();
    await opens[1].done();
    await started;
    expect(tabNames()).toEqual(['a.md', 'b.md']);
    expect(shown()).toBe(B);
  });

  it('opens what a later launch asked for, in a tab', async () => {
    await show(A);
    replies.take_open_paths = () => [B];
    void viewer.openRequested();
    await settle();
    expect(last(opens)).toMatchObject({ tab: 2, path: B });
    await last(opens).done();
    expect(tabNames()).toEqual(['a.md', 'b.md']);
    expect(selected()).toEqual(['b.md']);
  });
});

describe('page', () => {
  it('shows the document, its title, contents and word count', async () => {
    await show(A);
    expect(shown()).toBe(A);
    expect(last(titles)).toBe('a.md — md-viewer');
    expect(cur().toc.textContent).toBe(A);
    expect(shell.statusWords.textContent).toBe(`${(1284).toLocaleString()} 字`);
    expect(shell.statusDiagrams.textContent).toBe('');
  });

  it('closes a new tab whose document cannot be read, and keeps the others', async () => {
    await show(A);
    void viewer.open(B);
    expect(tabNames()).toEqual(['a.md', 'b.md']);
    await last(opens).fail('無法以 UTF-8 讀取此檔案');
    expect(tabNames()).toEqual(['a.md']);
    expect(shown()).toBe(A);
    expect(shell.toast.textContent).toContain('無法以 UTF-8 讀取此檔案');
    expect(last(titles)).toBe('a.md — md-viewer');
  });

  it('shows the empty screen again when the only document cannot be read', async () => {
    void viewer.open(A);
    await last(opens).fail('x');
    await settle();
    expect(tabNames()).toEqual([]);
    expect(shell.empty.hidden).toBe(false);
  });

  it('counts finished diagrams: done, failed and skipped, not those waiting or asking', async () => {
    await show(A, { html: box('d2', 'dg-0') + box('tikz', 'dg-1') + box('tikz', 'dg-2'), backendDiagrams: 3 });
    expect(shell.statusDiagrams.textContent).toBe('圖表 0/3 完成');
    viewer.onDiagramReady({ tab: 1, version: 1, id: 'dg-0', svg: '<svg></svg>' });
    viewer.onDiagramReady({ tab: 1, version: 1, id: 'dg-1', error: { type: 'consentRequired' } });
    viewer.onDiagramReady({ tab: 1, version: 1, id: 'dg-2', error: { type: 'consentRequired' } });
    await settle();
    expect(shell.statusDiagrams.textContent).toBe('圖表 1/3 完成');
    page().querySelector<HTMLElement>('.diagram-no')!.click();
    await settle();
    expect(shell.statusDiagrams.textContent).toBe('圖表 3/3 完成');
  });

  it('holds a diagram that arrives before its page', async () => {
    void viewer.open(A);
    viewer.onDiagramReady({ tab: 1, version: 1, id: 'dg-0', svg: '<svg id="new"></svg>' });
    await opens[0].done({ html: box('d2', 'dg-0'), backendDiagrams: 1 });
    expect(page().querySelector('#new')).not.toBeNull();
  });
});

describe('tabs', () => {
  it('opens a second file in a second tab and keeps each page while switching', async () => {
    await show(A);
    await show(B);
    expect(tabNames()).toEqual(['a.md', 'b.md']);
    expect(selected()).toEqual(['b.md']);
    expect(handle(tabOf('a.md')).title).toBe(A);
    // The ✕ is beside the tab, not in it, so assistive technology reaches it.
    expect(handle(tabOf('a.md')).querySelector('button')).toBeNull();
    expect(tabOf('a.md').querySelector('.tab-close')!.getAttribute('aria-label')).toBe('關閉 a.md');
    const pageOfB = page();
    handle(tabOf('a.md')).click();
    expect(shown()).toBe(A);
    expect(selected()).toEqual(['a.md']);
    expect(last(titles)).toBe('a.md — md-viewer');
    // B is still there, hidden, and was not read again.
    expect(pageOfB.isConnected).toBe(true);
    expect(pageOfB.closest('[hidden]')).not.toBeNull();
    expect(opens.length).toBe(2);
  });

  it('switches to the open tab instead of opening a file twice, whatever its case and slashes', async () => {
    await show(A);
    await show(B);
    void viewer.open('d:/D/A.MD');
    await settle();
    expect(opens.length).toBe(2);
    expect(tabNames()).toEqual(['a.md', 'b.md']);
    expect(selected()).toEqual(['a.md']);
  });

  it('opens a file asked for twice while loading in one tab', async () => {
    void viewer.open(A);
    void viewer.open(A);
    await settle();
    expect(opens.length).toBe(1);
    expect(tabEls()[0].classList.contains('loading')).toBe(true);
    await opens[0].done();
    expect(tabNames()).toEqual(['a.md']);
    expect(tabEls()[0].classList.contains('loading')).toBe(false);
  });

  it('closing the current tab shows its neighbour, and tells the backend', async () => {
    await show(A);
    await show(B);
    await show(C);
    handle(tabOf('b.md')).click();
    press({ key: 'w', ctrlKey: true });
    expect(tabNames()).toEqual(['a.md', 'c.md']);
    expect(shown()).toBe(C);
    tabOf('c.md').querySelector<HTMLElement>('.tab-close')!.click();
    expect(shown()).toBe(A);
    expect(called('close_tab')).toEqual([{ tab: 2 }, { tab: 3 }]);
    expect(last(titles)).toBe('a.md — md-viewer');
  });

  it('closes a tab in the background with a middle click, and leaves the current one', async () => {
    await show(A);
    await show(B);
    const down = new MouseEvent('mousedown', { button: 1, bubbles: true, cancelable: true });
    tabOf('a.md').dispatchEvent(down);
    expect(down.defaultPrevented).toBe(true);
    tabOf('a.md').dispatchEvent(new MouseEvent('auxclick', { button: 1, bubbles: true }));
    expect(tabNames()).toEqual(['b.md']);
    expect(shown()).toBe(B);
    expect(called('close_tab')).toEqual([{ tab: 1 }]);
  });

  it('closing the last tab shows the empty screen and keeps the window', async () => {
    await show(A);
    press({ key: 'W', ctrlKey: true });
    await settle();
    expect(tabNames()).toEqual([]);
    expect(viewer.current).toBeUndefined();
    expect(shell.empty.hidden).toBe(false);
    expect(shell.empty.textContent).toContain('recent.md');
    expect(shell.tabRow.hidden).toBe(true);
    expect([shell.printButton.disabled, shell.exportButton.disabled]).toEqual([true, true]);
    expect([shell.back.disabled, shell.forward.disabled]).toEqual([true, true]);
    expect(last(titles)).toBe('md-viewer');
    expect(shell.statusWords.textContent).toBe('');
    expect(press({ key: 'w', ctrlKey: true })).toBe(true);
  });

  it('cycles with Ctrl+Tab and Ctrl+Shift+Tab', async () => {
    await show(A);
    await show(B);
    await show(C);
    expect(press({ key: 'Tab', ctrlKey: true })).toBe(true);
    expect(selected()).toEqual(['a.md']);
    press({ key: 'Tab', ctrlKey: true });
    expect(selected()).toEqual(['b.md']);
    press({ key: 'Tab', ctrlKey: true, shiftKey: true });
    press({ key: 'Tab', ctrlKey: true, shiftKey: true });
    expect(selected()).toEqual(['c.md']);
  });

  it('drops a load that finishes after its tab was closed', async () => {
    void viewer.open(A);
    press({ key: 'w', ctrlKey: true });
    await opens[0].done();
    expect(tabNames()).toEqual([]);
    expect(shell.empty.hidden).toBe(false);
    expect(shell.root.querySelector('h1')).toBeNull();
  });

  it('sends each diagram to its own tab', async () => {
    await show(A, { html: box('d2', 'dg-0'), backendDiagrams: 1 });
    await show(B, { html: box('d2', 'dg-0'), backendDiagrams: 1 });
    const [pageA, pageB] = viewer.tabs.map((t) => t.page);
    viewer.onDiagramReady({ tab: 1, version: 1, id: 'dg-0', svg: '<svg id="a"></svg>' });
    expect(pageA.querySelector('#a')).not.toBeNull();
    expect(pageB.querySelector('#a')).toBeNull();
    // Tab 2's id with tab 1's version, and a tab that does not exist, change nothing.
    viewer.onDiagramReady({ tab: 2, version: 1, id: 'dg-0', svg: '<svg id="wrong"></svg>' });
    viewer.onDiagramReady({ tab: 9, version: 2, id: 'dg-0', svg: '<svg id="wrong"></svg>' });
    await settle();
    expect(shell.root.querySelector('#wrong')).toBeNull();
    expect(shell.statusDiagrams.textContent).toBe('圖表 0/1 完成');
    handle(tabOf('a.md')).click();
    expect(shell.statusDiagrams.textContent).toBe('圖表 1/1 完成');
  });

  it('keeps folds and the contents of each tab apart', async () => {
    const toc = [
      { level: 1, text: 'p', id: 'p' },
      { level: 2, text: 'c', id: 'c' },
    ];
    await show(A, { html: '<h1 id="p">p</h1><h2 id="c">c</h2>', toc });
    cur().toc.querySelector<HTMLElement>('.toc-toggle')!.click();
    const tocA = cur().toc;
    await show(B, { html: '<h1 id="p">p</h1><h2 id="c">c</h2>', toc });
    expect(cur().toc).not.toBe(tocA);
    expect(tocA.hidden).toBe(true);
    expect(cur().toc.querySelector<HTMLElement>('.toc-item[data-id="c"]')!.closest<HTMLElement>('.toc-row')!.hidden).toBe(false);
    handle(tabOf('a.md')).click();
    expect(tocA.hidden).toBe(false);
    expect(tocA.querySelector<HTMLElement>('.toc-item[data-id="c"]')!.closest<HTMLElement>('.toc-row')!.hidden).toBe(true);
  });

  it('a link to another document opens it in a tab and scrolls to its heading', async () => {
    await show(A);
    replies.resolve_link = () => ({ type: 'markdown', path: B, fragment: 'sec' });
    const scrolled: Element[] = [];
    Element.prototype.scrollIntoView = function () {
      scrolled.push(this);
    };
    void viewer.followLink('b.md#sec');
    await settle();
    expect(called('resolve_link')).toEqual([{ tab: 1, from: A, href: 'b.md#sec' }]);
    expect(last(opens)).toMatchObject({ tab: 2, path: B });
    await last(opens).done({ html: '<h2 id="sec">s</h2>' });
    expect(last(scrolled)?.id).toBe('sec');
    expect(tabNames()).toEqual(['a.md', 'b.md']);
  });

  it('a link to a document already open switches to its tab and scrolls there', async () => {
    await show(A);
    await show(B, { html: '<h1>b</h1><h2 id="sec">s</h2>' });
    handle(tabOf('a.md')).click();
    const scrolled: Element[] = [];
    Element.prototype.scrollIntoView = function () {
      scrolled.push(this);
    };
    replies.resolve_link = () => ({ type: 'markdown', path: B.toUpperCase(), fragment: 'sec' });
    await viewer.followLink('b.md#sec');
    await settle();
    expect(opens.length).toBe(2);
    expect(selected()).toEqual(['b.md']);
    expect(scrolled.filter((e) => e.closest('.page')).map((e) => e.id)).toEqual(['sec']);
  });

  it('reloads a tab whose first page arrived while hidden, if its file changed meanwhile', async () => {
    await show(A);
    void viewer.open(B);
    handle(tabOf('a.md')).click();
    await last(opens).done({ html: '<h1>old b</h1>' });
    viewer.onDocumentChanged(2, B);
    await settle();
    expect(opens.length).toBe(2);
    handle(tabOf('b.md')).click();
    expect(last(opens)).toMatchObject({ tab: 2, path: B });
    await last(opens).done({ html: '<h1>new b</h1>' });
    expect(shown()).toBe('new b');
  });

  it('reloads a hidden tab only when it is shown again', async () => {
    await show(A);
    await show(B);
    viewer.onDocumentChanged(1, A);
    await settle();
    expect(opens.length).toBe(2);
    handle(tabOf('a.md')).click();
    expect(last(opens)).toMatchObject({ tab: 1, path: A });
    await last(opens).done({ html: '<h1>new</h1>' });
    expect(shown()).toBe('new');
    expect(shell.statusRefresh.textContent).toBe('已於 14:32 自動重新整理');
  });

  it('shows a page that arrived while its tab was hidden when it is shown', async () => {
    await show(A);
    void viewer.open(B);
    handle(tabOf('a.md')).click();
    await last(opens).done({ html: '<h1>b</h1>' });
    expect(shown()).toBe(A);
    handle(tabOf('b.md')).click();
    expect(shown()).toBe('b');
    expect(last(titles)).toBe('b.md — md-viewer');
  });

  it('ignores a change for a tab that is closed', async () => {
    await show(A);
    press({ key: 'w', ctrlKey: true });
    viewer.onDocumentChanged(1, A);
    await settle();
    expect(opens.length).toBe(1);
  });

  it('keeps the selected tab in view', async () => {
    const seen: Element[] = [];
    Element.prototype.scrollIntoView = function () {
      seen.push(this);
    };
    await show(A);
    await show(B);
    handle(tabOf('a.md')).click();
    expect(seen).toContain(tabOf('a.md'));
  });
});

describe('automatic refresh', () => {
  it('reloads the same document, keeps the scroll position and says when', async () => {
    await show(A);
    scroller().scrollTop = 300;
    viewer.onDocumentChanged(1, A);
    await last(opens).done({ html: '<h1>new</h1>' });
    expect(last(opens).tab).toBe(1);
    expect(shown()).toBe('new');
    expect(scroller().scrollTop).toBe(300);
    expect(shell.statusRefresh.textContent).toBe('已於 14:32 自動重新整理');
    expect(shell.back.disabled).toBe(true);
  });

  it('reloads only the tab whose file changed', async () => {
    await show(A);
    await show(B);
    viewer.onDocumentChanged(2, B);
    expect(last(opens)).toMatchObject({ tab: 2, path: B });
    expect(opens.length).toBe(3);
  });

  it('lets only the latest request win', async () => {
    await show(A);
    void viewer.reload();
    viewer.onDocumentChanged(1, A);
    await opens[2].done({ html: '<h1>newest</h1>' });
    await opens[1].done({ html: '<h1>older</h1>' });
    expect(shown()).toBe('newest');
  });

  it('reads again a document that changed while being loaded', async () => {
    void viewer.open(A);
    viewer.onDocumentChanged(1, A);
    expect(opens.length).toBe(2);
    await opens[0].done({ html: '<h1>stale</h1>' });
    expect(shown()).toBeUndefined();
    await opens[1].done();
    expect(shown()).toBe(A);
    expect(shell.back.disabled).toBe(true);
  });
});

describe('backend and page', () => {
  it('reads the page on screen again when a failed load overtook another', async () => {
    await show(A);
    void viewer.reload();
    void viewer.reload();
    await opens[2].fail('x');
    expect(opens[3]).toMatchObject({ tab: 1, path: A });
    scroller().scrollTop = 70;
    await opens[3].done();
    await opens[1].done({ html: '<h1>late</h1>' });
    expect(shown()).toBe(A);
    expect(scroller().scrollTop).toBe(70);
  });

  it('does not read again after a failure that overtook nothing', async () => {
    await show(A);
    void viewer.reload();
    await last(opens).fail('x');
    expect(opens.length).toBe(2);
    expect(shown()).toBe(A);
    expect(tabNames()).toEqual(['a.md']);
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

  it('scrolls to a heading of this page, percent-encoded or not', async () => {
    const scrolled: Element[] = [];
    Element.prototype.scrollIntoView = function () {
      scrolled.push(this);
    };
    page().innerHTML = '<h2 id="安裝">s</h2>';
    await viewer.followLink('#%E5%AE%89%E8%A3%9D');
    expect(scrolled.map((e) => e.id)).toEqual(['安裝']);
  });

  it('leaves it to the backend to open another file, for this tab, and says when it only showed it', async () => {
    let how = 'opened';
    replies.open_file = () => how;
    replies.resolve_link = () => ({ type: 'other', path: 'D:\\d\\x.pdf' });
    await viewer.followLink('x.pdf');
    expect(called('open_file')).toEqual([{ tab: 1, path: 'D:\\d\\x.pdf' }]);
    expect(shell.statusRefresh.textContent).toBe('');
    how = 'revealed';
    replies.resolve_link = () => ({ type: 'other', path: 'D:\\d\\LICENSE' });
    await viewer.followLink('LICENSE');
    expect(called('open_file').length).toBe(2);
    expect(shell.statusRefresh.textContent).toBe('已在資料夾中顯示：LICENSE');
  });

  it('asks the backend about links of the tab they are in', async () => {
    await show(B);
    replies.resolve_link = () => ({ type: 'missing', path: 'x' });
    await viewer.followLink('x.txt');
    expect(called('resolve_link')).toEqual([{ tab: 2, from: B, href: 'x.txt' }]);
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
  it('passes the answer on for its tab and shows a failure in place of the waiting boxes', async () => {
    replies.allow_tikz = () => Promise.reject('無法儲存設定：x');
    await show(A);
    await show(B, { html: box('tikz', 'dg-0') + box('d2', 'dg-1'), backendDiagrams: 2 });
    viewer.onDiagramReady({ tab: 2, version: 2, id: 'dg-0', error: { type: 'consentRequired' } });
    page().querySelector<HTMLElement>('.diagram-always')!.click();
    await settle();
    expect(called('allow_tikz')).toEqual([{ tab: 2, path: B, version: 2, always: true }]);
    const [tikz, d2] = page().querySelectorAll<HTMLElement>('.diagram');
    expect(tikz.dataset.state).toBe('error');
    expect(tikz.textContent).toContain('無法儲存設定：x');
    expect(d2.dataset.state).toBe('pending');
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

  it('draws a hidden tab again only when it is shown', async () => {
    await show(A, { html: box('mermaid'), frontendDiagrams: 1 });
    await vi.waitFor(() => expect(mermaid.themes).toEqual(['default']));
    await show(B);
    shell.themeButton.click();
    shell.themeButton.click();
    await settle();
    expect(mermaid.themes).toEqual(['default']);
    handle(tabOf('a.md')).click();
    await vi.waitFor(() => expect(mermaid.themes).toEqual(['default', 'dark']));
  });
});

describe('input', () => {
  it('opens a picked file with Ctrl+O', async () => {
    expect(press({ key: 'o', ctrlKey: true })).toBe(true);
    await settle();
    expect(opens[0].path).toBe('D:\\d\\picked.md');
  });

  it('keeps the webview from printing or reloading by itself', () => {
    expect(press({ key: 'p', ctrlKey: true })).toBe(true);
    expect(press({ key: 'E', ctrlKey: true, shiftKey: true })).toBe(true);
    expect(press({ key: 'r', ctrlKey: true })).toBe(true);
    expect(press({ key: 'c', ctrlKey: true })).toBe(false);
  });

  it('reloads the current tab with F5', async () => {
    await show(A);
    await show(B);
    expect(press({ key: 'F5' })).toBe(true);
    expect(last(opens)).toMatchObject({ tab: 2, path: B });
  });

  it('opens every dropped markdown file in a tab, and nothing else', async () => {
    viewer.openDropped(['D:\\x.txt', 'D:\\y.MARKDOWN', 'D:\\z.md']);
    expect(opens.map((o) => o.path)).toEqual(['D:\\y.MARKDOWN', 'D:\\z.md']);
    await settle();
    expect(tabNames()).toEqual(['y.MARKDOWN', 'z.md']);
    viewer.openDropped(['D:\\x.txt']);
    expect(opens.length).toBe(2);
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

  it('holds back opening and switching tabs while printing, and opens what came meanwhile after', async () => {
    replies.take_open_paths = () => [C];
    await show(A);
    await show(B);
    viewer.setPrinting(true);
    void viewer.open(A);
    void viewer.openRequested();
    viewer.openDropped(['D:\\d\\d.md']);
    await settle();
    handle(tabOf('a.md')).click();
    tabOf('b.md').querySelector<HTMLElement>('.tab-close')!.click();
    for (const key of [
      { key: 'Tab', ctrlKey: true },
      { key: 'Tab', ctrlKey: true, shiftKey: true },
      { key: 'w', ctrlKey: true },
      { key: 'o', ctrlKey: true },
      { key: 'F5' },
    ]) {
      expect(press(key)).toBe(true);
    }
    await settle();
    expect(selected()).toEqual(['b.md']);
    expect(tabNames()).toEqual(['a.md', 'b.md']);
    expect(opens.length).toBe(2);
    expect(viewer.printed()).toMatchObject({ tab: 2, path: B });

    viewer.setPrinting(false);
    await settle();
    // In the order asked; a later launch's files waited in the backend until now.
    expect(opens.slice(2).map((o) => o.path)).toEqual(['D:\\d\\d.md', C]);
    expect(called('take_open_paths').length).toBe(2);
    expect(tabNames()).toEqual(['a.md', 'b.md', 'd.md', 'c.md']);
    expect(selected()).toEqual(['c.md']);
  });

  it('lets a tab in the background close while printing', async () => {
    await show(A);
    await show(B);
    viewer.setPrinting(true);
    tabOf('a.md').querySelector<HTMLElement>('.tab-close')!.click();
    expect(tabNames()).toEqual(['b.md']);
    expect(viewer.printed()).toMatchObject({ tab: 2 });
    viewer.setPrinting(false);
  });

  it('offers printing of the tab on screen once it shows a document', async () => {
    expect(buttons()).toEqual([true, true]);
    expect(viewer.printed()).toBeUndefined();
    await show(A);
    expect(buttons()).toEqual([false, false]);
    void viewer.open(B);
    expect(buttons()).toEqual([true, true]);
    expect(viewer.printed()).toBeUndefined();
    await last(opens).done();
    expect(viewer.printed()).toEqual({ tab: 2, path: B, page: page() });
    handle(tabOf('a.md')).click();
    expect(viewer.printed()).toMatchObject({ tab: 1, path: A });
  });

  it('is light while printing and draws the diagrams again', async () => {
    settings.theme = 'dark';
    await viewer.start();
    await show(A, { html: box('mermaid'), frontendDiagrams: 1 });
    await vi.waitFor(() => expect(mermaid.themes).toEqual(['dark']));

    viewer.setPrinting(true);
    expect(document.documentElement.dataset.theme).toBe('light');
    // Waiting can begin at once: the old drawing no longer counts.
    expect(page().querySelector('.diagram')!.getAttribute('data-state')).toBe('pending');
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

describe('contents and section history', () => {
  // A page laid out by hand: where each heading starts, and how far each page can scroll.
  // The last section is short, so its heading cannot reach the top.
  let layout: Record<string, number>;
  let maxScroll: number;
  const tops = new WeakMap<Element, number>();
  const saved = {
    rect: Element.prototype.getBoundingClientRect,
    scrollIntoView: Element.prototype.scrollIntoView,
    scrollTop: Object.getOwnPropertyDescriptor(Element.prototype, 'scrollTop')!,
  };
  const html = '<h1 id="s0">0</h1><h2 id="s1">1</h2><h2 id="s2">2</h2>';
  const toc = [
    { level: 1, text: '0', id: 's0' },
    { level: 2, text: '1', id: 's1' },
    { level: 2, text: '2', id: 's2' },
  ];
  const active = () => [...cur().toc.querySelectorAll<HTMLElement>('.toc-item.active')].map((i) => i.dataset.id);
  const top = () => scroller().scrollTop;
  const scrollTo = (y: number) => {
    scroller().scrollTop = y;
    scroller().dispatchEvent(new Event('scroll'));
  };
  /** Something above the headings grows, and the browser keeps the page still (scroll anchoring). */
  const growAbove = async (by: number) => {
    for (const id of ['s1', 's2']) layout[id] += by;
    maxScroll += by;
    scrollTo(top() + by);
    await settle();
  };
  const item = (id: string) => cur().toc.querySelector<HTMLElement>(`.toc-item[data-id="${id}"]`)!;

  beforeEach(() => {
    layout = { s0: 0, s1: 500, s2: 1000 };
    maxScroll = 800;
    Object.defineProperty(Element.prototype, 'scrollTop', {
      configurable: true,
      get() {
        return tops.get(this) ?? 0;
      },
      set(value: number) {
        tops.set(this, Math.max(0, Math.min(value, maxScroll)));
      },
    });
    Element.prototype.getBoundingClientRect = function () {
      const page = this.closest('.page');
      const y = this.id in layout && page ? layout[this.id] - page.scrollTop : 0;
      return { top: y, bottom: y, left: 0, right: 0, width: 0, height: 0, x: 0, y } as DOMRect;
    };
    Element.prototype.scrollIntoView = function () {
      // Tabs in the tab row are kept in view too.
      const page = this.closest('.page');
      if (page) page.scrollTop = layout[this.id];
    };
  });

  afterEach(() => {
    Element.prototype.getBoundingClientRect = saved.rect;
    Element.prototype.scrollIntoView = saved.scrollIntoView;
    Object.defineProperty(Element.prototype, 'scrollTop', saved.scrollTop);
  });

  it('follows the scroll position', async () => {
    await show(A, { html, toc });
    scrollTo(600);
    expect(active()).toEqual(['s1']);
  });

  it('marks a section jumped to from the contents, even one whose heading cannot reach the top', async () => {
    await show(A, { html, toc });
    item('s2').click();
    expect(top()).toBe(800);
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

  it('steps back and forward through contents jumps and # links, without reading the file again', async () => {
    await show(A, { html, toc });
    expect([shell.back.disabled, shell.forward.disabled]).toEqual([true, true]);
    item('s1').click();
    expect(top()).toBe(500);
    await viewer.followLink('#s2');
    expect(top()).toBe(800);
    expect([shell.back.disabled, shell.forward.disabled]).toEqual([false, true]);
    shell.back.click();
    expect(top()).toBe(500);
    expect(active()).toEqual(['s1']);
    shell.back.click();
    expect(top()).toBe(0);
    expect([shell.back.disabled, shell.forward.disabled]).toEqual([true, false]);
    shell.forward.click();
    shell.forward.click();
    expect(top()).toBe(800);
    expect(active()).toEqual(['s2']);
    expect(opens.length).toBe(1);
  });

  it('goes back to where the reader scrolled to, once they left the heading', async () => {
    await show(A, { html, toc });
    item('s1').click();
    scrollTo(620);
    item('s2').click();
    shell.back.click();
    expect(top()).toBe(620);
    expect(active()).toEqual(['s1']);
  });

  it('moves with Alt+← / Alt+→ and the side buttons of a mouse', async () => {
    await show(A, { html, toc });
    item('s1').click();
    expect(press({ key: 'ArrowLeft', altKey: true })).toBe(true);
    expect(top()).toBe(0);
    viewer.handleMouseButton(new MouseEvent('mouseup', { button: 4, cancelable: true }));
    expect(top()).toBe(500);
    viewer.handleMouseButton(new MouseEvent('mouseup', { button: 3, cancelable: true }));
    expect(top()).toBe(0);
  });

  it('keeps each tab its own history, and the arrows follow the tab on screen', async () => {
    await show(A, { html, toc });
    item('s1').click();
    item('s2').click();
    replies.resolve_link = () => ({ type: 'markdown', path: B, fragment: null });
    void viewer.followLink('b.md');
    await settle();
    await last(opens).done({ html, toc });
    // A link to another document goes into no history.
    expect([shell.back.disabled, shell.forward.disabled]).toEqual([true, true]);
    item('s1').click();
    handle(tabOf('a.md')).click();
    expect(top()).toBe(800);
    shell.back.click();
    shell.back.click();
    expect(top()).toBe(0);
    expect([shell.back.disabled, shell.forward.disabled]).toEqual([true, false]);
    handle(tabOf('b.md')).click();
    expect(top()).toBe(500);
    expect([shell.back.disabled, shell.forward.disabled]).toEqual([false, true]);
  });

  it('keeps the history through a reload, and uses the scroll offset of a heading that is gone', async () => {
    await show(A, { html, toc });
    item('s1').click();
    item('s2').click();
    viewer.onDocumentChanged(1, A);
    delete layout.s1;
    await last(opens).done({ html: '<h1 id="s0">0</h1><h2 id="s2">2</h2>', toc: [toc[0], toc[2]] });
    expect(shell.back.disabled).toBe(false);
    shell.back.click();
    expect(top()).toBe(500);
    shell.back.click();
    expect(top()).toBe(0);
    shell.forward.click();
    shell.forward.click();
    expect(top()).toBe(800);
  });
});

// The menu bar, as the user reaches it: titles, items by their label.
const menuTitle = (label: string) =>
  [...shell.menuBar.querySelectorAll<HTMLElement>('.menu-title')].find((el) => el.textContent!.startsWith(label))!;
const menuItem = (label: string) =>
  [...shell.menuBar.querySelectorAll<HTMLElement>('[role^="menuitem"]')].find(
    (el) => (el.getAttribute('aria-label') ?? el.querySelector('.menu-label')?.textContent) === label,
  )!;
const hover = (el: HTMLElement) => el.dispatchEvent(new MouseEvent('mouseenter'));
/** Clicks through the menu: a title, then items, opening submenus by hovering. */
function choose(...path: string[]) {
  menuTitle(path[0]).click();
  for (const label of path.slice(1, -1)) hover(menuItem(label));
  menuItem(path[path.length - 1]).click();
}

describe('menu bar', () => {
  it('sits above the toolbar, which has no open button any more', () => {
    expect(shell.menuBar.nextElementSibling).toBe(shell.root.querySelector('.toolbar'));
    expect(shell.root.querySelector('.toolbar')!.textContent).not.toContain('開啟');
    expect([...shell.menuBar.querySelectorAll('.menu-title')].map((el) => el.textContent)).toEqual([
      '檔案(F)',
      '檢視(V)',
      '說明(H)',
    ]);
  });

  it('opens a file and a recent file through the same opening as everything else', async () => {
    choose('檔案', '開啟…');
    await settle();
    expect(last(opens).path).toBe('D:\\d\\picked.md');
    replies.check_recent = () => true;
    choose('檔案', '開啟最近的檔案', 'D:\\d\\recent.md');
    await settle();
    expect(called('check_recent')).toEqual([{ path: 'D:\\d\\recent.md' }]);
    expect(last(opens).path).toBe('D:\\d\\recent.md');
  });

  it('shows a recent file by its name, then its folder, with the whole path as its name and tooltip', async () => {
    menuTitle('檔案').click();
    await settle();
    hover(menuItem('開啟最近的檔案'));
    const item = menuItem('D:\\d\\recent.md');
    expect(item.querySelector('.menu-label')!.textContent).toBe('recent.md');
    expect(item.querySelector('.menu-detail')!.textContent).toBe('D:\\d');
    expect(item.title).toBe('D:\\d\\recent.md');
  });

  it('reads the recent files when the menu opens', async () => {
    settings = { ...settings, recent_files: ['D:\\d\\new.md'] };
    menuTitle('檔案').click();
    await settle();
    hover(menuItem('開啟最近的檔案'));
    expect(menuItem('D:\\d\\new.md')).toBeDefined();
    expect(menuItem('D:\\d\\recent.md')).toBeUndefined();
  });

  it('a missing recent file is removed with a notice, and no tab opens for it', async () => {
    replies.check_recent = () => false;
    choose('檔案', '開啟最近的檔案', 'D:\\d\\recent.md');
    await settle();
    expect(opens).toHaveLength(0);
    expect(tabNames()).toEqual([]);
    expect(shell.toast.textContent).toBe('找不到 D:\\d\\recent.md，已從最近的檔案移除');
    // The empty screen's list loses it too.
    expect(shell.empty.textContent).not.toContain('recent.md');
  });

  it('the empty screen shows a recent file as the menu does: name, folder, whole path as tooltip and name', async () => {
    const button = shell.empty.querySelector<HTMLElement>('li button')!;
    expect(button.querySelector('.recent-name')!.textContent).toBe('recent.md');
    expect(button.querySelector('.recent-folder')!.textContent).toBe('D:\\d');
    expect(button.title).toBe('D:\\d\\recent.md');
    expect(button.getAttribute('aria-label')).toBe('D:\\d\\recent.md');
  });

  it('the empty screen opens recent files the same way', async () => {
    replies.check_recent = () => false;
    shell.empty.querySelector<HTMLElement>('li button')!.click();
    await settle();
    expect(opens).toHaveLength(0);
    expect(shell.toast.textContent).toContain('已從最近的檔案移除');
  });

  it('a recent file still opens when its check cannot be answered', async () => {
    replies.check_recent = () => {
      throw { code: 'settingsNotSaved', detail: 'locked' };
    };
    choose('檔案', '開啟最近的檔案', 'D:\\d\\recent.md');
    await settle();
    expect(last(opens).path).toBe('D:\\d\\recent.md');
  });

  it('clears the recent files', async () => {
    choose('檔案', '開啟最近的檔案', '清除清單');
    await settle();
    expect(called('clear_recent')).toHaveLength(1);
    expect(shell.empty.querySelector('li')).toBeNull();
    menuTitle('檔案').click();
    hover(menuItem('開啟最近的檔案'));
    expect(menuItem('沒有最近的檔案').getAttribute('aria-disabled')).toBe('true');
    expect(menuItem('清除清單').getAttribute('aria-disabled')).toBe('true');
  });

  it('print, export and close tab are disabled without a document', async () => {
    menuTitle('檔案').click();
    for (const label of ['列印…', '匯出 PDF…', '關閉分頁']) {
      expect(menuItem(label).getAttribute('aria-disabled'), label).toBe('true');
    }
    menuTitle('檔案').click();
    await show(A);
    menuTitle('檔案').click();
    for (const label of ['列印…', '匯出 PDF…', '關閉分頁']) {
      expect(menuItem(label).hasAttribute('aria-disabled'), label).toBe(false);
    }
    expect(menuItem('列印…').querySelector('.menu-shortcut')!.textContent).toBe('Ctrl+P');
  });

  it('prints, exports and closes the tab on screen', async () => {
    const printed = vi.fn();
    const exported = vi.fn();
    shell.printButton.addEventListener('click', printed);
    shell.exportButton.addEventListener('click', exported);
    await show(A);
    choose('檔案', '列印…');
    choose('檔案', '匯出 PDF…');
    expect([printed.mock.calls.length, exported.mock.calls.length]).toEqual([1, 1]);
    choose('檔案', '關閉分頁');
    expect(tabNames()).toEqual([]);
    choose('檔案', '結束');
    expect(exited).toBe(true);
  });

  it('print, export and close tab look disabled while printing', async () => {
    await show(A);
    viewer.setPrinting(true);
    menuTitle('檔案').click();
    for (const label of ['列印…', '匯出 PDF…', '關閉分頁']) {
      expect(menuItem(label).getAttribute('aria-disabled'), label).toBe('true');
    }
    viewer.setPrinting(false);
  });

  it('exit waits until printing or exporting ends', async () => {
    await show(A);
    viewer.setPrinting(true);
    choose('檔案', '結束');
    expect(exited).toBe(false);
    viewer.setPrinting(false);
    expect(exited).toBe(true);
  });

  it('menu actions are held while printing', async () => {
    replies.check_recent = () => true;
    await show(A);
    await show(B);
    viewer.setPrinting(true);
    choose('檔案', '開啟…');
    choose('檔案', '開啟最近的檔案', 'D:\\d\\recent.md');
    choose('檔案', '關閉分頁');
    await settle();
    expect(tabNames()).toEqual(['a.md', 'b.md']);
    expect(selected()).toEqual(['b.md']);
    expect(opens).toHaveLength(2);
    viewer.setPrinting(false);
    await settle();
    expect(opens.map((o) => o.path)).toEqual([A, B, 'D:\\d\\picked.md', 'D:\\d\\recent.md']);
  });

  it('toggles the contents and checks it', () => {
    menuTitle('檢視').click();
    expect(menuItem('目錄').getAttribute('aria-checked')).toBe('true');
    menuItem('目錄').click();
    expect(shell.tocPane.hidden).toBe(true);
    menuTitle('檢視').click();
    expect(menuItem('目錄').getAttribute('aria-checked')).toBe('false');
  });

  it('the theme menu checks the current theme and switches it', () => {
    menuTitle('檢視').click();
    hover(menuItem('主題'));
    const checked = () =>
      ['跟隨系統', '淺色', '深色'].filter((label) => menuItem(label).getAttribute('aria-checked') === 'true');
    expect(checked()).toEqual(['跟隨系統']);
    menuItem('深色').click();
    expect(document.documentElement.dataset.theme).toBe('dark');
    expect(called('update_ui_settings')).toEqual([{ theme: 'dark' }]);
    choose('檢視', '主題', '淺色');
    menuTitle('檢視').click();
    hover(menuItem('主題'));
    expect(checked()).toEqual(['淺色']);
  });

  it('opens the project page and the dialogs of the help menu', async () => {
    choose('說明', '專案網頁');
    expect(urls).toEqual(['https://github.com/kamira/md-viewer']);
    choose('說明', '關於 md-viewer');
    await settle();
    const about = shell.root.querySelector('dialog')!;
    expect(about.textContent).toContain('版本 0.2.0');
    expect(about.textContent).toContain('MIT');
    expect(about.textContent).toContain('https://github.com/kamira/md-viewer');
    about.querySelector<HTMLElement>('.dialog-close')!.click();
    expect(shell.root.querySelector('dialog')).toBeNull();
    choose('說明', '快捷鍵');
    const shortcuts = shell.root.querySelector('dialog')!;
    for (const keys of ['Ctrl+O', 'Ctrl+P', 'Ctrl+Shift+E', 'Ctrl+W', 'Ctrl+Tab', 'Alt+←', 'F5 / Ctrl+R', 'Alt+F / Alt+V / Alt+H']) {
      expect(shortcuts.textContent).toContain(keys);
    }
  });

  it('opens with Alt+F through the window keys, and leaves Alt+← to the history', async () => {
    press({ key: 'f', altKey: true });
    expect(menuTitle('檔案').getAttribute('aria-expanded')).toBe('true');
    press({ key: 'Escape' });
    press({ key: 'Escape' });
    expect(menuTitle('檔案').getAttribute('aria-expanded')).toBe('false');
    expect(press({ key: 'ArrowLeft', altKey: true })).toBe(true);
    expect(shell.menuBar.contains(document.activeElement)).toBe(false);
  });
});

describe('language', () => {
  afterEach(() => setLanguage('zh-TW'));

  it('follows the system language when the setting says so, or is unknown', async () => {
    for (const [language, sys, word] of [
      ['system', 'en-US', 'File'],
      ['system', 'zh-HK', '檔案'],
      ['fr', 'en-GB', 'File'],
      ['en', 'zh-TW', 'File'],
    ] as const) {
      system = sys;
      settings = { ...settings, language: language as never };
      await viewer.start();
      expect(menuTitle(word), `${language} ${sys}`).toBeDefined();
    }
    expect(document.documentElement.lang).toBe('en');
  });

  it('the language menu switches at once, saves it, and checks it', () => {
    choose('檢視', '語言', 'English');
    expect(called('update_ui_settings')).toEqual([{ language: 'en' }]);
    expect(shell.tocButton.textContent).toBe('Contents');
    expect(document.documentElement.lang).toBe('en');
    menuTitle('View').click();
    hover(menuItem('Language'));
    expect(menuItem('English').getAttribute('aria-checked')).toBe('true');
    menuItem('System').click();
    expect(called('update_ui_settings')).toEqual([{ language: 'en' }, { language: 'system' }]);
    expect(shell.tocButton.textContent).toBe('目錄');
    expect(document.documentElement.lang).toBe('zh-Hant');
  });

  it('switching language relabels what is on screen', async () => {
    const tikz = '<div class="diagram" data-lang="tikz" data-id="dg-0" data-state="pending"><pre class="diagram-src">x</pre></div>';
    const d2 = '<div class="diagram" data-lang="d2" data-id="dg-1" data-state="pending"><pre class="diagram-src">y</pre></div>';
    const html = `<h1 id="a">A</h1><h2 id="b">B</h2>${tikz}${d2}`;
    const toc = [{ level: 1, text: 'A', id: 'a' }, { level: 2, text: 'B', id: 'b' }];
    await show(A, { html, toc, backendDiagrams: 2 });
    viewer.onDiagramReady({ tab: 1, version: 1, id: 'dg-0', error: { type: 'consentRequired' } });
    viewer.onDiagramReady({ tab: 1, version: 1, id: 'dg-1', error: { type: 'missingTool', tool: 'd2' } });
    viewer.onDocumentChanged(1, A);
    await last(opens).done({ html, toc, backendDiagrams: 2 });
    viewer.onDiagramReady({ tab: 1, version: 2, id: 'dg-0', error: { type: 'consentRequired' } });
    viewer.onDiagramReady({ tab: 1, version: 2, id: 'dg-1', error: { type: 'missingTool', tool: 'd2' } });
    await show(B);
    handle(tabOf('a.md')).click();

    choose('檢視', '語言', 'English');
    const text = shell.root.textContent!;
    expect(shell.statusRefresh.textContent).toBe('Refreshed automatically at 14:32');
    expect(shell.statusWords.textContent).toBe('1,284 words');
    expect(shell.statusDiagrams.textContent).toBe('Diagrams 1/2 done');
    expect(tabOf('a.md').querySelector('.tab-close')!.getAttribute('aria-label')).toBe('Close a.md');
    expect(shell.tabRow.getAttribute('aria-label')).toBe('Tabs');
    expect(shell.back.getAttribute('aria-label')).toBe('Back');
    expect(shell.themeButton.title).toBe('Theme: System');
    expect(cur().toc.querySelector('.toc-toggle')!.getAttribute('aria-label')).toBe('Subheadings of “A”');
    expect(page().textContent).toContain('d2 not found');
    expect(page().textContent).toContain('Run once');
    // The document's own text stays as it is.
    expect(page().querySelector('h1')!.textContent).toBe('A');
    expect(text.replace(/D:\\d\\[ab]\.md/g, '').match(/.{0,20}[\u4e00-\u9fff]+.{0,20}/g)).toBeNull();
  });

  it('the empty screen follows the language', () => {
    choose('檢視', '語言', 'English');
    expect(shell.empty.textContent).toContain('Drop a .md file here');
  });
});

describe('tab row and assistive technology', () => {
  it('links each tab to its page', async () => {
    await show(A);
    await show(B);
    for (const tab of viewer.tabs) {
      const h = handle(tab.button);
      expect(tab.scroller.getAttribute('role')).toBe('tabpanel');
      expect(h.getAttribute('aria-controls')).toBe(tab.scroller.id);
      expect(tab.scroller.getAttribute('aria-labelledby')).toBe(h.id);
      expect(document.getElementById(h.id)).toBe(h);
    }
    expect(new Set(viewer.tabs.map((t) => t.scroller.id)).size).toBe(2);
  });

  it('moves between tabs with ← and →, Home and End, when a tab has the focus', async () => {
    await show(A);
    await show(B);
    await show(C);
    const keyOn = (el: HTMLElement, key: string) => {
      const event = new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true });
      el.dispatchEvent(event);
      return event.defaultPrevented;
    };
    handle(tabOf('c.md')).focus();
    expect(keyOn(handle(tabOf('c.md')), 'ArrowRight')).toBe(true);
    expect(selected()).toEqual(['a.md']);
    expect(document.activeElement).toBe(handle(tabOf('a.md')));
    keyOn(handle(tabOf('a.md')), 'ArrowLeft');
    expect(selected()).toEqual(['c.md']);
    keyOn(handle(tabOf('c.md')), 'Home');
    expect(selected()).toEqual(['a.md']);
    keyOn(handle(tabOf('a.md')), 'End');
    expect(selected()).toEqual(['c.md']);
    // Not while printing: the tab on screen is what is printed.
    viewer.setPrinting(true);
    keyOn(handle(tabOf('c.md')), 'ArrowLeft');
    expect(selected()).toEqual(['c.md']);
    viewer.setPrinting(false);
  });
});

describe('a document that nests too deeply', () => {
  const tooDeep = { code: 'tooDeep', depth: 200_000 };
  const dialog = () => shell.root.querySelector<HTMLDialogElement>('.app-dialog');
  const button = (text: string) =>
    [...(dialog()?.querySelectorAll('button') ?? [])].find((b) => b.textContent === text)!;

  it('asks first, then shows the text as it is', async () => {
    void viewer.open(A);
    await last(opens).fail(tooDeep);
    expect(dialog()!.querySelector('h2')!.textContent).toBe('a.md');
    expect(dialog()!.textContent).toContain('此文件巢狀層數異常深（200,000 層），開啟可能讓程式長時間沒有回應。');
    expect(dialog()!.getAttribute('aria-describedby')).toBe('dialog-message');
    // The safer answer has the focus.
    expect(document.activeElement).toBe(button('取消'));
    button('以純文字顯示').click();
    await settle();
    expect(dialog()).toBeNull();
    expect(last(called('open_document'))).toEqual({ tab: 1, path: A, plain: true });
    await last(opens).done({ html: '<pre class="plain-source">&lt;div&gt;</pre>', toc: [], plain: true });
    expect(page().querySelector('pre.plain-source')!.textContent).toBe('<div>');
    expect(tabNames()).toEqual(['a.md']);
  });

  it('a new tab goes when the user cancels', async () => {
    void viewer.open(A);
    await last(opens).fail(tooDeep);
    button('取消').click();
    await settle();
    expect(dialog()).toBeNull();
    expect(tabNames()).toEqual([]);
    expect(called('close_tab')).toEqual([{ tab: 1 }]);
    expect(called('open_document')).toHaveLength(1);
    expect(shell.toast.hidden).toBe(true);
  });

  it('Escape is a cancel', async () => {
    void viewer.open(A);
    await last(opens).fail(tooDeep);
    dialog()!.dispatchEvent(new Event('close'));
    await settle();
    expect(tabNames()).toEqual([]);
  });

  it('a page already shown stays when its file becomes too deep and the user cancels', async () => {
    await show(A);
    viewer.onDocumentChanged(1, A);
    await last(opens).fail(tooDeep);
    button('取消').click();
    await settle();
    expect(tabNames()).toEqual(['a.md']);
    expect(shown()).toBe(A);
    expect(called('close_tab')).toEqual([]);
  });

  it('keeps showing the text when the file changes again', async () => {
    void viewer.open(A);
    await last(opens).fail(tooDeep);
    button('以純文字顯示').click();
    await settle();
    await last(opens).done({ html: '<pre class="plain-source">x</pre>', toc: [], plain: true });
    viewer.onDocumentChanged(1, A);
    expect(last(called('open_document'))).toEqual({ tab: 1, path: A, plain: true });
  });

  it('asks the same about a document that makes far too many elements', async () => {
    void viewer.open(A);
    await last(opens).fail({ code: 'tooLarge', elements: 1_234_567 });
    expect(dialog()!.textContent).toContain(
      '此文件的結構異常龐大，開啟可能讓程式長時間沒有回應或用光記憶體。',
    );
    button('以純文字顯示').click();
    await settle();
    expect(last(called('open_document'))).toEqual({ tab: 1, path: A, plain: true });
  });

  it('asks about two documents one after the other', async () => {
    void viewer.open(A);
    void viewer.open(B);
    const [a, b] = opens.slice(-2);
    await a.fail(tooDeep);
    await b.fail({ code: 'tooLarge', elements: 70_000 });
    // One question at a time: the first is not taken for a cancel.
    expect(shell.root.querySelectorAll('.app-dialog')).toHaveLength(1);
    expect(dialog()!.querySelector('h2')!.textContent).toBe('a.md');
    button('以純文字顯示').click();
    await settle();
    expect(dialog()!.querySelector('h2')!.textContent).toBe('b.md');
    expect(dialog()!.textContent).toContain('此文件的結構異常龐大');
    button('取消').click();
    await settle();
    expect(dialog()).toBeNull();
    expect(called('open_document').filter((args) => args?.plain)).toEqual([{ tab: 1, path: A, plain: true }]);
    expect(tabNames()).toEqual(['a.md']);
  });

  it('asks a tab once when its file is saved again while it asks', async () => {
    await show(A);
    viewer.onDocumentChanged(1, A);
    await last(opens).fail(tooDeep);
    viewer.onDocumentChanged(1, A);
    await last(opens).fail(tooDeep);
    expect(shell.root.querySelectorAll('.app-dialog')).toHaveLength(1);
    button('以純文字顯示').click();
    await settle();
    // The one answer is for the latest read, and nothing more is asked.
    expect(dialog()).toBeNull();
    expect(called('open_document').filter((args) => args?.plain)).toEqual([{ tab: 1, path: A, plain: true }]);
    await last(opens).done({ html: '<pre class="plain-source">x</pre>', toc: [], plain: true });
    expect(dialog()).toBeNull();
    expect(page().querySelector('pre.plain-source')).not.toBeNull();
  });

  it('does not ask about a tab closed while it waited', async () => {
    void viewer.open(A);
    void viewer.open(B);
    const [a, b] = opens.slice(-2);
    await a.fail(tooDeep);
    await b.fail(tooDeep);
    viewer.close(viewer.tabs.find((tab) => tab.path === B)!);
    button('取消').click();
    await settle();
    expect(dialog()).toBeNull();
  });

  it('says it in English', async () => {
    setLanguage('en');
    void viewer.open(A);
    await last(opens).fail({ code: 'tooDeep', depth: 600 });
    expect(dialog()!.textContent).toContain('This document nests unusually deeply (600 levels).');
    expect(button('Show as plain text')).toBeDefined();
    expect(button('Cancel')).toBeDefined();
    setLanguage('zh-TW');
  });
});

describe('held-back images in a tab', () => {
  const img = (i: number) => `<img src="http://mdimg.localhost/1/abc/${i}" alt="i${i}">`;

  it('shows a note for each, and loads one once the backend agrees', async () => {
    replies.allow_image = () => undefined;
    await show(A, {
      html: `<p>${img(0)} ${img(1)}</p>`,
      blockedImages: [{ index: 1, bytes: 1.2 * 1024 ** 3, reason: 'tooLarge' }],
    });
    expect([...page().querySelectorAll('img')].map((el) => el.alt)).toEqual(['i0']);
    expect(page().querySelector('.image-held-text')!.textContent).toBe('圖片太大（1.2 GB），未載入');
    page().querySelector<HTMLButtonElement>('.image-load')!.click();
    await settle();
    expect(called('allow_image')).toEqual([{ tab: 1, version: 1, index: 1 }]);
    expect([...page().querySelectorAll('img')].map((el) => el.alt)).toEqual(['i0', 'i1']);
  });

  it('reports a refusal and keeps the note', async () => {
    replies.allow_image = () => Promise.reject({ code: 'outdated' });
    await show(A, { html: img(0), blockedImages: [{ index: 0, bytes: 99, reason: 'totalTooLarge' }] });
    page().querySelector<HTMLButtonElement>('.image-load')!.click();
    await settle();
    expect(page().querySelector('img')).toBeNull();
    expect(shell.toast.textContent).toContain('畫面上的文件已變更');
  });

  it('says the note again when the language changes', async () => {
    await show(A, { html: img(0), blockedImages: [{ index: 0, bytes: 1.2 * 1024 ** 3, reason: 'tooLarge' }] });
    setLanguage('en');
    expect(page().querySelector('.image-held-text')!.textContent).toBe('Image too large (1.2 GB); not loaded');
    setLanguage('zh-TW');
  });
});

describe('large diagrams in a tab', () => {
  const big = (id: string) =>
    `<div class="diagram" data-lang="d2" data-id="${id}" data-large="204800" data-state="pending"><pre class="diagram-src">x</pre></div>`;

  it('asks the backend to draw one when the user says so', async () => {
    replies.draw_large_diagram = () => undefined;
    await show(A, { html: big('dg-0'), backendDiagrams: 1, diagramLimit: 100 * 1024 });
    const el = page().querySelector<HTMLElement>('.diagram')!;
    expect(el.dataset.state).toBe('large');
    expect(el.textContent).toContain('圖表很大（200 KB），繪製時視窗可能暫時沒有回應');
    // Waiting for the user is not done.
    expect(shell.statusDiagrams.textContent).toBe("圖表 0/1 完成");
    el.querySelector('button')!.click();
    await settle();
    expect(called('draw_large_diagram')).toEqual([{ tab: 1, version: 1, id: 'dg-0' }]);
    expect(el.dataset.state).toBe('pending');
    viewer.onDiagramReady({ tab: 1, version: 1, id: 'dg-0', svg: '<svg id="drawn"></svg>' });
    expect(el.querySelector('#drawn')).not.toBeNull();
  });

  it('shows the failure when the backend refuses', async () => {
    replies.draw_large_diagram = () => Promise.reject({ code: 'outdated' });
    await show(A, { html: big('dg-0'), backendDiagrams: 1, diagramLimit: 100 * 1024 });
    page().querySelector<HTMLElement>('.diagram button')!.click();
    await settle();
    const el = page().querySelector<HTMLElement>('.diagram')!;
    expect(el.dataset.state).toBe('error');
    expect(el.textContent).toContain('畫面上的文件已變更');
  });

  it('a frontend one over the page’s limit waits too', async () => {
    await show(A, {
      html: box('mermaid').replace('>x<', `>${'a'.repeat(2000)}<`),
      frontendDiagrams: 1,
      diagramLimit: 1000,
    });
    const el = page().querySelector<HTMLElement>('.diagram')!;
    expect(el.dataset.state).toBe('large');
    expect(mermaid.themes).toEqual([]);
    el.querySelector('button')!.click();
    await settle();
    await settle();
    expect(el.dataset.state).toBe('done');
    expect(called('draw_large_diagram')).toEqual([]);
  });
});

