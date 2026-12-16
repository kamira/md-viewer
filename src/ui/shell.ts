// The window around the documents (design 7b, and v0.2.0's tabs): menu bar,
// toolbar, tab row, contents, status bar, the empty screen and short notices.

import { t } from '../i18n';
import { pathLabel } from './pathLabel';

export interface Shell {
  root: HTMLElement;
  /** Holds the menu bar. */
  menuBar: HTMLElement;
  back: HTMLButtonElement;
  forward: HTMLButtonElement;
  tocButton: HTMLButtonElement;
  themeButton: HTMLButtonElement;
  printButton: HTMLButtonElement;
  exportButton: HTMLButtonElement;
  /** One tab per document, under the toolbar. */
  tabRow: HTMLElement;
  tocPane: HTMLElement;
  tocTitle: HTMLElement;
  /** Holds each tab's contents list; only the current one is shown. */
  tocList: HTMLElement;
  divider: HTMLElement;
  /** Holds each tab's scrolling page, and the empty screen. */
  content: HTMLElement;
  empty: HTMLElement;
  statusRefresh: HTMLElement;
  statusDiagrams: HTMLElement;
  statusWords: HTMLElement;
  toast: HTMLElement;
}

const TOC_MIN = 120;
const TOC_MAX = 600;

// The words are put in by `labelShell`, in the interface language.
const MARKUP = `
<div class="menubar" data-el="menuBar"></div>
<header class="toolbar">
  <button type="button" data-el="back" disabled>←</button>
  <button type="button" data-el="forward" disabled>→</button>
  <button type="button" data-el="tocButton"></button>
  <span class="spacer"></span>
  <button type="button" data-el="themeButton"></button>
  <button type="button" data-el="printButton" disabled></button>
  <button type="button" data-el="exportButton" disabled></button>
</header>
<div class="tabs" role="tablist" data-el="tabRow" hidden></div>
<div class="panes">
  <aside class="toc" data-el="tocPane">
    <div class="toc-title" data-el="tocTitle"></div>
    <div class="toc-lists" data-el="tocList"></div>
  </aside>
  <div class="divider" data-el="divider"></div>
  <main class="content" data-el="content">
    <div class="empty" data-el="empty" hidden></div>
  </main>
</div>
<footer class="status">
  <span data-el="statusRefresh"></span>
  <span class="spacer"></span>
  <span data-el="statusDiagrams"></span>
  <span data-el="statusWords"></span>
</footer>
<div class="toast" data-el="toast" role="status" hidden></div>
`;

export function createShell(root: HTMLElement): Shell {
  root.classList.add('app');
  root.innerHTML = MARKUP;
  // Looked up once, while the page holds nothing a document could fake.
  const parts = Object.fromEntries(
    [...root.querySelectorAll<HTMLElement>('[data-el]')].map((el) => [el.dataset.el, el]),
  );
  const shell = { root, ...parts } as unknown as Shell;
  labelShell(shell);
  return shell;
}

/** Puts the shell's own words in, in the interface language. */
export function labelShell(shell: Shell): void {
  const label = (el: HTMLElement, name: string, title = name) => {
    el.setAttribute('aria-label', name);
    el.title = title;
  };
  label(shell.back, t('back'), t('backTitle'));
  label(shell.forward, t('forward'), t('forwardTitle'));
  shell.tocButton.textContent = t('toc');
  shell.printButton.textContent = t('print');
  shell.printButton.title = t('printTitle');
  shell.exportButton.textContent = t('exportPdf');
  shell.exportButton.title = t('exportTitle');
  shell.tabRow.setAttribute('aria-label', t('tabs'));
  shell.tocTitle.textContent = t('toc');
}

export function setTocWidth(shell: Shell, width: number): number {
  const clamped = Math.round(Math.min(TOC_MAX, Math.max(TOC_MIN, width)));
  shell.root.style.setProperty('--toc-width', `${clamped}px`);
  return clamped;
}

/** Lets the contents be dragged wider; `done` gets the width it was left at. */
export function resizableToc(shell: Shell, done: (width: number) => void): void {
  const { divider, tocPane } = shell;
  divider.addEventListener('pointerdown', (down: PointerEvent) => {
    down.preventDefault();
    divider.setPointerCapture?.(down.pointerId);
    const left = tocPane.getBoundingClientRect().left;
    let width: number | undefined;
    const move = (e: PointerEvent) => (width = setTocWidth(shell, e.clientX - left));
    const up = () => {
      divider.removeEventListener('pointermove', move);
      divider.removeEventListener('pointerup', up);
      divider.removeEventListener('pointercancel', up);
      if (width !== undefined) done(width);
    };
    divider.addEventListener('pointermove', move);
    divider.addEventListener('pointerup', up);
    divider.addEventListener('pointercancel', up);
  });
}

export function showEmpty(shell: Shell, recent: string[], open: (path: string) => void): void {
  const heading = document.createElement('p');
  heading.className = 'empty-hint';
  heading.textContent = t('emptyHint');
  const title = document.createElement('p');
  title.className = 'empty-recent';
  title.textContent = t('emptyRecent');
  title.hidden = recent.length === 0;
  const list = document.createElement('ul');
  list.append(
    ...recent.map((path) => {
      const item = document.createElement('li');
      const button = document.createElement('button');
      button.type = 'button';
      // The file name in full, then its folder shortened; the whole path as tooltip and name.
      const { name, folder } = pathLabel(path);
      const nameNode = document.createElement('span');
      nameNode.className = 'recent-name';
      nameNode.textContent = name;
      button.append(nameNode);
      if (folder) {
        const folderNode = document.createElement('span');
        folderNode.className = 'recent-folder';
        folderNode.textContent = folder;
        button.append(folderNode);
      }
      button.title = path;
      button.setAttribute('aria-label', path);
      button.addEventListener('click', () => open(path));
      item.append(button);
      return item;
    }),
  );
  shell.empty.replaceChildren(heading, title, list);
  shell.empty.hidden = false;
}

let toastTimer: ReturnType<typeof setTimeout> | undefined;

/** A short notice, with a button for each of `actions`. */
export function showToast(shell: Shell, message: string, actions: [label: string, run: () => void][] = []): void {
  shell.toast.textContent = message;
  shell.toast.append(
    ...actions.map(([label, run]) => {
      const button = document.createElement('button');
      button.type = 'button';
      button.textContent = label;
      button.addEventListener('click', run);
      return button;
    }),
  );
  shell.toast.hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => (shell.toast.hidden = true), 5000);
}
