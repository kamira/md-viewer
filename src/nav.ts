// Where links lead, and the sections visited in a tab.

/** A place in a document: a heading, or else a scroll position. */
export interface Entry {
  fragment?: string;
  scrollY: number;
}

/** The sections visited in one tab, and where in that list the reader is. */
export class History {
  private entries: Entry[] = [];
  private index = -1;

  push(entry: Entry): void {
    this.entries.splice(this.index + 1, Infinity, { ...entry });
    this.index = this.entries.length - 1;
  }

  /** Starts over with `entry` alone, as when a document is opened. */
  reset(entry: Entry): void {
    this.entries = [];
    this.index = -1;
    this.push(entry);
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

  /** The entry the reader is at, to note where they are now. */
  current(): Entry | undefined {
    return this.entries[this.index];
  }
}

export function classifyHref(href: string): 'fragment' | 'external' | 'local' {
  if (href.startsWith('#')) return 'fragment';
  // `//host/…` takes the scheme of the page; it is not a file.
  if (/^(https?:|mailto:|\/\/)/i.test(href)) return 'external';
  return 'local';
}

export function fileName(path: string): string {
  return path.split(/[\\/]/).pop() ?? path;
}

const XLINK = 'http://www.w3.org/1999/xlink';

/** The href of the link an event happened in, HTML or SVG, shadow trees included. */
function linkOf(event: Event): string | null {
  for (const target of event.composedPath()) {
    // A button is the application's own (the sanitizer removes the document's),
    // and it is what a click in it is for, even inside a link.
    if (target instanceof Element && target.localName === 'button') return null;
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
