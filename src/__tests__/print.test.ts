// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { exportPdf, initPrinting, printDocument, waitForDiagrams } from '../print';
import { createShell, type Shell } from '../ui/shell';

const box = (state: string) => `<div class="diagram" data-lang="mermaid" data-state="${state}"></div>`;

const settle = async () => {
  for (let i = 0; i < 5; i++) await new Promise((r) => setTimeout(r, 0));
};

function page(html: string): HTMLElement {
  const root = document.createElement('article');
  root.innerHTML = html;
  document.body.replaceChildren(root);
  return root;
}

const finish = (el: Element, state = 'done') => el.setAttribute('data-state', state);

/** What a promise has come to so far. */
function watch(promise: Promise<unknown>) {
  const seen = { state: 'waiting' };
  promise.then(
    () => (seen.state = 'resolved'),
    () => (seen.state = 'rejected'),
  );
  return seen;
}

describe('waitForDiagrams', () => {
  it('resolves when last pending finishes', async () => {
    const root = page(box('pending') + box('pending'));
    const counts: number[] = [];
    const seen = watch(waitForDiagrams(root, (n) => counts.push(n), new AbortController().signal));
    const [first, second] = root.children;

    finish(first);
    await settle();
    expect(seen.state).toBe('waiting');
    finish(second, 'error');
    await settle();

    expect(seen.state).toBe('resolved');
    expect(counts).toEqual([2, 1]);
  });

  it('rejects on abort', async () => {
    const root = page(box('pending'));
    const abort = new AbortController();
    const waiting = waitForDiagrams(root, () => {}, abort.signal);
    abort.abort();
    await expect(waiting).rejects.toMatchObject({ name: 'AbortError' });
  });

  it('rejects when already aborted', async () => {
    const abort = new AbortController();
    abort.abort();
    await expect(waitForDiagrams(page(''), () => {}, abort.signal)).rejects.toMatchObject({ name: 'AbortError' });
  });

  it('does not wait for a TikZ question, a skipped box or an error', async () => {
    const root = page(box('consent') + box('skipped') + box('error') + box('done'));
    await waitForDiagrams(root, () => expect.unreachable(), new AbortController().signal);
  });

  it('waits for boxes of a page that replaces the one it started on', async () => {
    const root = page(box('pending'));
    const seen = watch(waitForDiagrams(root, () => {}, new AbortController().signal));
    root.innerHTML = box('pending');
    await settle();
    expect(seen.state).toBe('waiting');
    finish(root.firstElementChild!);
    await settle();
    expect(seen.state).toBe('resolved');
  });
});

const DOC = 'D:\\我的 文件\\architecture.md';
const OUT = 'D:\\我的 文件\\architecture.pdf';

let shell: Shell;
let path: string | undefined;
let log: unknown[];
let chosen: string | null;
let backend: (command: string) => Promise<unknown>;

beforeEach(() => {
  const root = document.createElement('div');
  document.body.replaceChildren(root);
  shell = createShell(root);
  path = DOC;
  log = [];
  chosen = OUT;
  backend = async () => undefined;
  window.print = () => {
    log.push('window.print');
    window.dispatchEvent(new Event('afterprint'));
  };
  initPrinting({
    shell,
    currentPath: () => path,
    setPrinting: (on) => log.push(on ? 'light' : 'restore'),
    saveDialog: async (options) => {
      log.push(['save', options]);
      return chosen;
    },
    invoke: (command, args) => {
      log.push([command, args]);
      return backend(command);
    },
    reveal: async (file) => void log.push(['reveal', file]),
  });
});

afterEach(() => vi.useRealTimers());

const dialog = () => document.querySelector<HTMLDialogElement>('.print-wait');
/** A button of the dialog or the notice; the toolbar has some of the same names. */
const press = (text: string) =>
  [...document.querySelectorAll('.print-wait button, .toast button')].find((b) => b.textContent === text)!.dispatchEvent(
    new MouseEvent('click'),
  );

describe('printDocument', () => {
  it('prints in the light theme and then puts the theme back', async () => {
    shell.document.innerHTML = box('done');
    await printDocument();
    expect(log).toEqual(['light', 'window.print', 'restore']);
    expect(dialog()).toBeNull();
  });

  it('stays light until the print dialog is closed', async () => {
    window.print = () => void log.push('window.print');
    const printing = printDocument();
    await settle();
    expect(log).toEqual(['light', 'window.print']);
    window.dispatchEvent(new Event('afterprint'));
    await printing;
    expect(log).toEqual(['light', 'window.print', 'restore']);
  });

  it('says how many diagrams it waits for, and prints when they are done', async () => {
    shell.document.innerHTML = box('pending') + box('pending');
    const printing = printDocument();
    expect(dialog()?.textContent).toContain('等待 2 張圖表完成…');
    const [first, second] = shell.document.children;
    finish(first);
    await settle();
    expect(dialog()?.textContent).toContain('等待 1 張圖表完成…');
    finish(second);
    await printing;
    expect(log).toEqual(['light', 'window.print', 'restore']);
    expect(dialog()).toBeNull();
  });

  it('prints at once when told not to wait', async () => {
    shell.document.innerHTML = box('pending');
    const printing = printDocument();
    press('不等了，直接輸出');
    await printing;
    expect(log).toEqual(['light', 'window.print', 'restore']);
    expect(dialog()).toBeNull();
  });

  it('prints nothing when cancelled', async () => {
    shell.document.innerHTML = box('pending');
    const printing = printDocument();
    press('取消');
    await printing;
    expect(log).toEqual(['light', 'restore']);
    expect(dialog()).toBeNull();
  });

  it('is cancelled by Escape', async () => {
    shell.document.innerHTML = box('pending');
    const printing = printDocument();
    dialog()!.dispatchEvent(new Event('cancel', { cancelable: true }));
    await printing;
    expect(log).toEqual(['light', 'restore']);
  });

  it('does nothing without a document', async () => {
    path = undefined;
    await printDocument();
    expect(log).toEqual([]);
  });

  it('ignores a second request while one is under way', async () => {
    shell.document.innerHTML = box('pending');
    const printing = printDocument();
    await printDocument();
    await exportPdf(DOC);
    expect(document.querySelectorAll('.print-wait')).toHaveLength(1);
    press('取消');
    await printing;
    expect(log).toEqual(['light', 'restore']);
  });
});

describe('exportPdf', () => {
  const saved = [
    'save',
    { defaultPath: 'D:\\我的 文件\\architecture.pdf', filters: [{ name: 'PDF', extensions: ['pdf'] }] },
  ];

  it('asks for a file beside the document and exports to it alone', async () => {
    await exportPdf(DOC);
    expect(log).toEqual([saved, 'light', ['export_pdf', { outPath: OUT }], 'restore']);
    expect(shell.toast.hidden).toBe(false);
    expect(shell.toast.textContent).toContain('已匯出 architecture.pdf');
  });

  it('replaces the Markdown extension whatever its case', async () => {
    path = 'D:\\d\\a.b.MARKDOWN';
    chosen = null;
    await exportPdf(path);
    expect(log).toEqual([['save', { defaultPath: 'D:\\d\\a.b.pdf', filters: [{ name: 'PDF', extensions: ['pdf'] }] }]]);
  });

  it('does nothing when no file is chosen', async () => {
    chosen = null;
    await exportPdf(DOC);
    expect(log).toEqual([saved]);
    expect(shell.toast.hidden).toBe(true);
  });

  it('waits for the diagrams first, and can be cancelled then', async () => {
    shell.document.innerHTML = box('pending');
    const exporting = exportPdf(DOC);
    await settle();
    expect(dialog()?.textContent).toContain('等待 1 張圖表完成…');
    press('取消');
    await exporting;
    expect(log).toEqual([saved, 'light', 'restore']);
  });

  it('opens or shows the exported file from the notice', async () => {
    await exportPdf(DOC);
    log = [];
    press('開啟');
    press('顯示於資料夾');
    await settle();
    expect(log).toEqual([
      ['open_file', { path: OUT }],
      ['reveal', OUT],
    ]);
  });

  it('takes the notice away after 5 seconds', async () => {
    vi.useFakeTimers();
    await exportPdf(DOC);
    vi.advanceTimersByTime(4999);
    expect(shell.toast.hidden).toBe(false);
    vi.advanceTimersByTime(1);
    expect(shell.toast.hidden).toBe(true);
  });

  it('reports a failed export and puts the theme back', async () => {
    backend = async () => Promise.reject('PDF 匯出失敗');
    await exportPdf(DOC);
    expect(shell.toast.textContent).toBe('PDF 匯出失敗');
    expect(log[log.length - 1]).toBe('restore');
  });

  it('falls back to the print dialog where the backend cannot export', async () => {
    backend = async () => Promise.reject('unsupported');
    await exportPdf(DOC);
    expect(log).toEqual([saved, 'light', ['export_pdf', { outPath: OUT }], 'window.print', 'restore']);
    expect(shell.toast.hidden).toBe(true);
  });

  it('does not export another document than the one asked about', async () => {
    shell.document.innerHTML = box('pending');
    const exporting = exportPdf(DOC);
    await settle();
    path = 'D:\\d\\other.md';
    finish(shell.document.firstElementChild!);
    await exporting;
    expect(log).toEqual([saved, 'light', 'restore']);
    expect(shell.toast.textContent).toBe('畫面上的文件已變更，未匯出 PDF');
  });
});
