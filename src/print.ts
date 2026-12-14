// Printing and exporting to PDF: the light theme, waiting for the diagrams,
// then the system's print dialog or the backend's PDF writer.

import { pendingCount } from './diagrams';
import { fileName } from './nav';
import './styles/print.css';
import { showToast, type Shell } from './ui/shell';

/** Everything outside the page that printing needs. */
export interface PrintHost {
  shell: Shell;
  /** The document on screen. */
  currentPath(): string | undefined;
  /** Shows the page light, redrawing what needs it, or as it was. */
  setPrinting(on: boolean): void;
  saveDialog(options: { defaultPath: string; filters: { name: string; extensions: string[] }[] }): Promise<string | null>;
  invoke(command: string, args?: Record<string, unknown>): Promise<unknown>;
  /** Shows a file, selected, in its folder. */
  reveal(path: string): Promise<void>;
}

let host: PrintHost;
/** One print or export at a time. */
let busy = false;

export function initPrinting(printHost: PrintHost): void {
  host = printHost;
}

/** Resolves once no diagram under `root` is still being drawn. */
export function waitForDiagrams(root: HTMLElement, onProgress: (n: number) => void, signal: AbortSignal): Promise<void> {
  return new Promise((resolve, reject) => {
    if (signal.aborted) return reject(signal.reason);
    let last = 0;
    const observer = new MutationObserver(() => check());
    const abort = () => {
      observer.disconnect();
      reject(signal.reason);
    };
    const check = () => {
      const pending = pendingCount(root);
      if (pending > 0) {
        if (pending !== last) onProgress((last = pending));
        return;
      }
      observer.disconnect();
      signal.removeEventListener('abort', abort);
      resolve();
    };
    signal.addEventListener('abort', abort, { once: true });
    observer.observe(root, { subtree: true, childList: true, attributeFilter: ['data-state'] });
    check();
  });
}

/** Waits for the diagrams behind a dialog; false if the user cancelled. */
async function diagramsReady(): Promise<boolean> {
  const { shell } = host;
  if (pendingCount(shell.document) === 0) return true;

  const abort = new AbortController();
  let cancelled = false;
  const stop = (cancel: boolean) => {
    cancelled = cancel;
    abort.abort();
  };
  const dialog = document.createElement('dialog');
  dialog.className = 'print-wait';
  const message = document.createElement('p');
  const button = (text: string, onClick: () => void) => {
    const element = document.createElement('button');
    element.type = 'button';
    element.textContent = text;
    element.addEventListener('click', onClick);
    return element;
  };
  dialog.append(message, button('不等了，直接輸出', () => stop(false)), button('取消', () => stop(true)));
  // Escape.
  dialog.addEventListener('cancel', (event) => {
    event.preventDefault();
    stop(true);
  });
  shell.root.append(dialog);
  if (dialog.showModal) dialog.showModal();
  else dialog.open = true;

  try {
    await waitForDiagrams(shell.document, (n) => (message.textContent = `等待 ${n} 張圖表完成…`), abort.signal);
  } catch (error) {
    if (!abort.signal.aborted) throw error;
  } finally {
    dialog.remove();
  }
  return !cancelled;
}

/** Resolves when the print dialog is closed. */
function systemPrint(): Promise<void> {
  return new Promise((resolve) => {
    window.addEventListener('afterprint', () => resolve(), { once: true });
    window.print();
  });
}

/** Runs `output` on the light page, once the diagrams are ready. */
async function asPrinted(output: () => Promise<void>): Promise<void> {
  host.setPrinting(true);
  try {
    if (await diagramsReady()) await output();
  } finally {
    host.setPrinting(false);
  }
}

/** Runs one job, unless another is under way, and reports its failure. */
async function exclusively(job: () => Promise<void>): Promise<void> {
  if (busy) return;
  busy = true;
  try {
    await job();
  } catch (error) {
    showToast(host.shell, String(error));
  } finally {
    busy = false;
  }
}

export async function printDocument(): Promise<void> {
  if (host.currentPath() === undefined) return;
  await exclusively(() => asPrinted(systemPrint));
}

export async function exportPdf(currentPath: string): Promise<void> {
  await exclusively(async () => {
    const outPath = await host.saveDialog({
      defaultPath: `${currentPath.replace(/\.(md|markdown)$/i, '')}.pdf`,
      filters: [{ name: 'PDF', extensions: ['pdf'] }],
    });
    if (!outPath) return;
    await asPrinted(async () => {
      // The keyboard and the file watcher work behind the dialogs.
      if (host.currentPath() !== currentPath) throw '畫面上的文件已變更，未匯出 PDF';
      try {
        await host.invoke('export_pdf', { outPath });
      } catch (error) {
        if (error !== 'unsupported') throw error;
        return systemPrint();
      }
      exported(outPath);
    });
  });
}

function exported(path: string): void {
  const attempt = (work: Promise<unknown>) => void work.catch((error) => showToast(host.shell, String(error)));
  showToast(host.shell, `已匯出 ${fileName(path)}`, [
    // The backend opens it: the page may not open paths itself.
    ['開啟', () => attempt(host.invoke('open_file', { path }))],
    ['顯示於資料夾', () => attempt(host.reveal(path))],
  ]);
}
