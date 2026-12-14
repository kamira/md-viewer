// Where links lead, what may be opened, and the pages visited.

export interface Entry {
  path: string;
  fragment?: string;
  scrollY: number;
}

export class History {
  private entries: Entry[] = [];
  private index = -1;

  get position(): number {
    return this.index;
  }

  push(entry: Entry): void {
    this.entries.splice(this.index + 1, Infinity, { ...entry });
    this.index = this.entries.length - 1;
  }

  back(): Entry | undefined {
    return this.canBack() ? { ...this.entries[--this.index] } : undefined;
  }

  forward(): Entry | undefined {
    return this.canForward() ? { ...this.entries[++this.index] } : undefined;
  }

  canBack(): boolean {
    return this.index > 0;
  }

  canForward(): boolean {
    return this.index < this.entries.length - 1;
  }

  /** Notes where the reader is in the current page. */
  updateScroll(y: number): void {
    const current = this.entries[this.index];
    if (current) current.scrollY = y;
  }

  /** Returns to an earlier `position`, after a page could not be shown. */
  goTo(position: number): void {
    if (position >= 0 && position < this.entries.length) this.index = position;
  }
}

export function classifyHref(href: string): 'fragment' | 'external' | 'local' {
  if (href.startsWith('#')) return 'fragment';
  // `//host/…` takes the scheme of the page; it is not a file.
  if (/^(https?:|mailto:|\/\/)/i.test(href)) return 'external';
  return 'local';
}

const EXECUTABLE = new Set(
  'exe bat cmd com ps1 psm1 vbs vbe js jse wsf wsh msi msp lnk scr hta cpl reg jar appx msix'.split(' '),
);

export function fileName(path: string): string {
  return path.split(/[\\/]/).pop() ?? path;
}

/** Whether opening `path` could run it. The backend checks the same again. */
export function isExecutable(path: string): boolean {
  // Windows drops trailing dots and spaces from a name.
  const name = fileName(path).replace(/[. ]+$/, '');
  // A `:` names an alternate data stream, which hides the real extension.
  if (name.includes(':') && !/^[a-z]:$/i.test(name)) return true;
  const dot = name.lastIndexOf('.');
  return dot >= 0 && EXECUTABLE.has(name.slice(dot + 1).toLowerCase());
}

const XLINK = 'http://www.w3.org/1999/xlink';

/** The href of the link an event happened in, HTML or SVG, shadow trees included. */
function linkOf(event: Event): string | null {
  for (const target of event.composedPath()) {
    if (!(target instanceof Element) || (target.localName !== 'a' && target.localName !== 'area')) continue;
    const href = target.getAttribute('href') ?? target.getAttributeNS(XLINK, 'href') ?? target.getAttribute('xlink:href');
    if (href !== null) return href;
  }
  return null;
}

/**
 * Takes every link away from the webview: `follow` gets the clicked ones, and
 * no other way of using a link does anything.
 */
export function installLinkHandler(root: Document, follow: (href: string) => void): void {
  const handle = (event: Event) => {
    const href = linkOf(event);
    if (href === null) return;
    event.preventDefault();
    if (event.type === 'click' && href.trim() !== '') follow(href.trim());
  };
  // Capturing, so that nothing in a diagram can stop the event first.
  // `auxclick` and the context menu would open links in a new window.
  for (const type of ['click', 'auxclick', 'contextmenu']) root.addEventListener(type, handle, true);
}
