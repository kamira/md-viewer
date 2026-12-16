// How a file path is shown where there is little room, as in the recent files:
// the file name in full, then its folder, shortened in the middle so that both
// ends stay readable.

export interface PathLabel {
  /** The file name, never shortened. */
  name: string;
  /** The folder, at most `max` characters; empty for a bare name. */
  folder: string;
}

const ELLIPSIS = '…';

/** Splits `path` into its file name and its folder, shortened to `max` characters. */
export function pathLabel(path: string, max = 48): PathLabel {
  const cut = Math.max(path.lastIndexOf('\\'), path.lastIndexOf('/'));
  if (cut < 0) return { name: path, folder: '' };
  return { name: path.slice(cut + 1), folder: shortenFolder(path.slice(0, cut), max) };
}

/**
 * Shortens `folder` to at most `max` characters by leaving out whole folders
 * from its middle: the first one (the drive or the root) and as many of the
 * last ones as fit stay.
 */
export function shortenFolder(folder: string, max: number): string {
  if (folder.length <= max) return folder;
  const sep = folder.includes('\\') ? '\\' : '/';
  const parts = folder.split(/[\\/]/);
  const head = parts[0] + sep + ELLIPSIS;
  let tail = '';
  for (let i = parts.length - 1; i > 0; i--) {
    const next = sep + parts[i] + tail;
    if (head.length + next.length > max) break;
    tail = next;
  }
  if (tail) return head + tail;
  // Not even the last folder fits after the head: keep the end of the last one.
  const last = parts[parts.length - 1];
  return ELLIPSIS + last.slice(Math.max(0, last.length - (max - 1)));
}
