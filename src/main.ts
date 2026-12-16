// Connects the viewer to Tauri and to the window's events.

import { getVersion } from '@tauri-apps/api/app';
import { invoke } from '@tauri-apps/api/core';
import { getCurrentWebviewWindow } from '@tauri-apps/api/webviewWindow';
import { open } from '@tauri-apps/plugin-dialog';
import { openUrl, revealItemInDir } from '@tauri-apps/plugin-opener';
import type { BackendResult } from './diagrams';
import { installLinkHandler } from './nav';
import { exportPdf, initPrinting, printDocument } from './print';
import './styles/app.css';
import './styles/content.css';
import './styles/syntax.css';
import { createShell } from './ui/shell';
import { Viewer } from './viewer';

const appWindow = getCurrentWebviewWindow();
const dark = window.matchMedia('(prefers-color-scheme: dark)');

const shell = createShell(document.querySelector<HTMLElement>('#app')!);
const viewer = new Viewer(shell, {
  invoke,
  openUrl: (url) => openUrl(url),
  pickFile: () => open({ multiple: false, filters: [{ name: 'Markdown', extensions: ['md', 'markdown'] }] }),
  setTitle: (title) => void appWindow.setTitle(title),
  prefersDark: () => dark.matches,
  now: () => new Date(),
  systemLanguage: () => navigator.language,
  exit: () => void appWindow.close(),
  appVersion: () => getVersion(),
});

initPrinting({
  shell,
  current: () => viewer.printed(),
  setPrinting: (on) => viewer.setPrinting(on),
  invoke,
  reveal: (path) => revealItemInDir(path),
});
shell.printButton.addEventListener('click', () => void printDocument());
shell.exportButton.addEventListener('click', () => {
  const shown = viewer.printed();
  if (shown) void exportPdf(shown.tab, shown.path);
});

installLinkHandler(document, (href) => void viewer.followLink(href));
// Key up too: Alt alone, pressed and let go, goes to the menu bar.
for (const type of ['keydown', 'keyup'] as const) {
  document.addEventListener(type, (event) => viewer.handleKey(event));
}
for (const type of ['mousedown', 'mouseup'] as const) {
  document.addEventListener(type, (event) => viewer.handleMouseButton(event));
}
dark.addEventListener('change', () => viewer.systemThemeChanged());

async function start(): Promise<void> {
  // Listen first: opening a document can send events at once.
  await appWindow.listen<BackendResult>('diagram-ready', (event) => viewer.onDiagramReady(event.payload));
  await appWindow.listen<{ tab: number; path: string }>('document-changed', (event) =>
    viewer.onDocumentChanged(event.payload.tab, event.payload.path),
  );
  // A later launch of the application left a file to open.
  await appWindow.listen('open-requested', () => void viewer.openRequested());
  await appWindow.onDragDropEvent((event) => {
    if (event.payload.type === 'drop') viewer.openDropped(event.payload.paths);
  });
  await viewer.start();
}

void start();
