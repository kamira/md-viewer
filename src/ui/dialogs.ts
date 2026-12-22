// The Help menu's dialogs: the keyboard shortcuts, and about md-viewer.

import { t, type MessageId } from '../i18n';
import type { Shell } from './shell';

export const PROJECT_URL = 'https://kamira.github.io/md-viewer/';

const node = <K extends keyof HTMLElementTagNameMap>(tag: K, className = '', text = ''): HTMLElementTagNameMap[K] => {
  const el = document.createElement(tag);
  if (className) el.className = className;
  el.textContent = text;
  return el;
};

/**
 * Shows a modal dialog with a title, `body` and `actions`, and focuses `focus`.
 * Esc closes it. A dialog already open is closed first.
 */
function openDialog(shell: Shell, title: string, body: Node[], actions: HTMLButtonElement[], focus: HTMLElement): HTMLDialogElement {
  const dialog = node('dialog', 'app-dialog');
  const heading = node('h2', 'dialog-title', title);
  heading.id = 'dialog-title';
  dialog.setAttribute('aria-labelledby', heading.id);
  const row = node('div', 'dialog-actions');
  row.append(...actions);
  dialog.append(heading, ...body, row);
  showModal(shell, dialog, focus);
  return dialog;
}

/** Shows `dialog`, an `.app-dialog`, in place of one already open, and removes it once closed. */
export function showModal(shell: Shell, dialog: HTMLDialogElement, focus: HTMLElement): void {
  // Whoever had the focus gets it back.
  const before = document.activeElement;
  dialog.addEventListener('close', () => {
    dialog.remove();
    if (before instanceof HTMLElement && before.isConnected) before.focus({ preventScroll: true });
  });
  // Its own `close` handler settles what it was asked.
  shell.root.querySelector('.app-dialog')?.dispatchEvent(new Event('close'));
  shell.root.append(dialog);
  if (dialog.showModal) dialog.showModal();
  else dialog.open = true;
  focus.focus();
}

export function closeDialog(dialog: HTMLDialogElement): void {
  if (dialog.close) dialog.close();
  else dialog.dispatchEvent(new Event('close'));
}

function dialogButton(className: string, text: string, onClick: () => void): HTMLButtonElement {
  const button = node('button', className, text);
  button.type = 'button';
  button.addEventListener('click', onClick);
  return button;
}

/** A modal dialog with a title, `body` and a close button; Esc closes it too. */
export function showDialog(shell: Shell, title: string, body: Node[]): HTMLDialogElement {
  let dialog: HTMLDialogElement | undefined;
  const close = dialogButton('dialog-close', t('close'), () => dialog && closeDialog(dialog));
  dialog = openDialog(shell, title, body, [close], close);
  return dialog;
}

/** Why the backend did not render a document. */
export type TooComplex = { kind: 'deep'; depth: number } | { kind: 'large'; elements: number };

/** Each window's last question asked or waiting: the next one waits for its answer. */
const asking = new WeakMap<Shell, Promise<unknown>>();

/**
 * Asks what to do with `name`, a document too complex to render: true to show
 * its text as it is, false (also Esc, or another dialog) to leave it. Several
 * such questions are asked one after another, each once the one before it is
 * answered; one no longer `wanted` by then is not asked, and is false.
 */
export function askTooComplex(
  shell: Shell,
  name: string,
  problem: TooComplex,
  wanted: () => boolean = () => true,
): Promise<boolean> {
  const before = asking.get(shell) ?? Promise.resolve();
  const answer = before.then(() => (wanted() ? ask(shell, name, problem) : false));
  asking.set(shell, answer);
  return answer;
}

function ask(shell: Shell, name: string, problem: TooComplex): Promise<boolean> {
  return new Promise((resolve) => {
    let plain = false;
    let dialog: HTMLDialogElement | undefined;
    const answer = (value: boolean) => {
      plain = value;
      if (dialog) closeDialog(dialog);
    };
    const text =
      problem.kind === 'deep'
        ? t('tooDeep', { n: problem.depth.toLocaleString() })
        : t('tooLarge');
    const message = node('p', 'dialog-message', text);
    message.id = 'dialog-message';
    const show = dialogButton('dialog-plain', t('showPlain'), () => answer(true));
    // The safer answer has the focus.
    const cancel = dialogButton('dialog-cancel', t('cancel'), () => answer(false));
    dialog = openDialog(shell, name, [message], [show, cancel], cancel);
    dialog.setAttribute('aria-describedby', message.id);
    dialog.addEventListener('close', () => resolve(plain));
  });
}

const SHORTCUTS: [keys: string, what: MessageId][] = [
  ['Ctrl+O', 'scOpen'],
  ['Ctrl+P', 'scPrint'],
  ['Ctrl+Shift+E', 'scExport'],
  ['Ctrl+W', 'scCloseTab'],
  ['Ctrl+Tab', 'scNextTab'],
  ['Ctrl+Shift+Tab', 'scPrevTab'],
  ['Alt+←', 'scBack'],
  ['Alt+→', 'scForward'],
  ['F5 / Ctrl+R', 'scReload'],
  ['Alt', 'scMenu'],
  ['Alt+F / Alt+V / Alt+H', 'scMenuKeys'],
  ['← / →', 'scTabRow'],
  ['← / →', 'scTocFold'],
  ['Enter', 'scZoomOpen'],
  ['+ / − / 0', 'scZoom'],
  ['← / → / ↑ / ↓', 'scZoomMove'],
];

export function showShortcuts(shell: Shell): HTMLDialogElement {
  const table = node('table', 'shortcuts');
  for (const [keys, what] of SHORTCUTS) {
    const row = table.insertRow();
    const key = row.insertCell();
    key.append(node('kbd', '', keys));
    row.insertCell().textContent = t(what);
  }
  return showDialog(shell, t('shortcutsTitle'), [table]);
}

export function showAbout(shell: Shell, version: string, openUrl: (url: string) => void): HTMLDialogElement {
  const link = node('button', 'dialog-link', PROJECT_URL);
  link.type = 'button';
  link.addEventListener('click', () => openUrl(PROJECT_URL));
  const project = node('p');
  project.append(link);
  return showDialog(shell, t('aboutTitle'), [
    node('p', 'about-name', 'md-viewer'),
    node('p', '', t('aboutTagline')),
    node('p', 'about-version', t('aboutVersion', { version })),
    node('p', '', t('aboutLicense')),
    project,
  ]);
}
