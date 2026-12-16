// Printing and exporting to PDF: the light theme, waiting for the diagrams,
// then the system's print dialog or the backend's PDF writer.

import { pendingCount } from './diagrams';
import { errorText, language, t } from './i18n';
import { fileName } from './nav';
import './styles/print.css';
import { showToast, type Shell } from './ui/shell';

/** The tab on screen: the only one printed or exported. */
export interface PrintedTab {
  tab: number;
  path: string;
  /** Its rendered page. */
  page: HTMLElement;
}

/** Everything outside the page that printing needs. */
export interface PrintHost {
  shell: Shell;
  /** The tab on screen, if it shows a document. */
  current(): PrintedTab | undefined;
  /** Shows the page light, redrawing what needs it, or as it was. */
  setPrinting(on: boolean): void;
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

/** Waits for the diagrams of `page` behind a dialog; false if the user cancelled. */
async function diagramsReady(page: HTMLElement): Promise<boolean> {
  const { shell } = host;
  if (pendingCount(page) === 0) return true;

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
  dialog.append(message, button(t('outputNow'), () => stop(false)), button(t('cancel'), () => stop(true)));
  // Escape.
  dialog.addEventListener('cancel', (event) => {
    event.preventDefault();
    stop(true);
  });
  shell.root.append(dialog);
  if (dialog.showModal) dialog.showModal();
  else dialog.open = true;

  try {
    await waitForDiagrams(page, (n) => (message.textContent = t('waitDiagrams', { n })), abort.signal);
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

/** Runs `output` on the light page, once the diagrams of `page` are ready. */
async function asPrinted(page: HTMLElement, output: () => Promise<void>): Promise<void> {
  host.setPrinting(true);
  try {
    if (await diagramsReady(page)) await output();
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
    showToast(host.shell, errorText(error));
  } finally {
    busy = false;
  }
}

/** Prints the tab on screen. */
export async function printDocument(): Promise<void> {
  const shown = host.current();
  if (shown === undefined) return;
  await exclusively(() =>
    asPrinted(shown.page, async () => {
      // The keyboard, a later launch and the file watcher work behind the dialog.
      const now = host.current();
      if (now?.tab !== shown.tab || now.path !== shown.path) throw t('printOutdated');
      return systemPrint();
    }),
  );
}

/** Exports `tab`, which shows `path`, while it is the one on screen. */
export async function exportPdf(tab: number, path: string): Promise<void> {
  const shown = host.current();
  if (shown?.tab !== tab) return;
  await exclusively(() =>
    asPrinted(shown.page, async () => {
      // The keyboard and the file watcher work behind the dialog.
      const now = host.current();
      if (now?.tab !== tab || now.path !== path) throw { code: 'exportOutdated' };
      let written: unknown;
      try {
        // The backend asks for the file: the page does not get to name one.
        // Its dialog speaks the interface language.
        written = await host.invoke('export_pdf', { tab, language: language() });
      } catch (error) {
        if ((error as { code?: unknown } | null)?.code !== 'unsupported') throw error;
        return systemPrint();
      }
      if (typeof written === 'string') exported(tab, written);
    }),
  );
}

function exported(tab: number, path: string): void {
  const attempt = (work: Promise<unknown>) => void work.catch((error) => showToast(host.shell, errorText(error)));
  showToast(host.shell, t('exported', { name: fileName(path) }), [
    // The backend opens it, for the tab that wrote it: the page may not open paths itself.
    [t('openFile'), () => attempt(host.invoke('open_file', { tab, path }))],
    [t('revealInFolder'), () => attempt(host.reveal(path))],
  ]);
}
