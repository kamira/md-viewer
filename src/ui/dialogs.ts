// The Help menu's dialogs: the keyboard shortcuts, and about md-viewer.

import { t, type MessageId } from '../i18n';
import type { Shell } from './shell';

export const PROJECT_URL = 'https://github.com/kamira/md-viewer';

const node = <K extends keyof HTMLElementTagNameMap>(tag: K, className = '', text = ''): HTMLElementTagNameMap[K] => {
  const el = document.createElement(tag);
  if (className) el.className = className;
  el.textContent = text;
  return el;
};

/** A modal dialog with a title, `body` and a close button; Esc closes it too. */
export function showDialog(shell: Shell, title: string, body: Node[]): HTMLDialogElement {
  const dialog = node('dialog', 'app-dialog');
  const heading = node('h2', 'dialog-title', title);
  heading.id = 'dialog-title';
  dialog.setAttribute('aria-labelledby', heading.id);
  const close = node('button', 'dialog-close', t('close'));
  close.type = 'button';
  close.addEventListener('click', () => {
    if (dialog.close) dialog.close();
    else dialog.dispatchEvent(new Event('close'));
  });
  const actions = node('div', 'dialog-actions');
  actions.append(close);
  dialog.append(heading, ...body, actions);
  // Whoever had the focus gets it back.
  const before = document.activeElement;
  dialog.addEventListener('close', () => {
    dialog.remove();
    if (before instanceof HTMLElement && before.isConnected) before.focus();
  });
  shell.root.querySelector('.app-dialog')?.remove();
  shell.root.append(dialog);
  if (dialog.showModal) dialog.showModal();
  else dialog.open = true;
  close.focus();
  return dialog;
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
