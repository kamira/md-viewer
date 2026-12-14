// The table of contents and which of its headings the reader is in.

export interface TocEntry {
  level: number;
  text: string;
  id: string;
}

export function buildToc(container: HTMLElement, toc: TocEntry[], onPick: (id: string) => void): void {
  const top = Math.min(...toc.map((entry) => entry.level));
  container.replaceChildren(
    ...toc.map((entry) => {
      // Buttons, not links: there is nothing to navigate.
      const item = document.createElement('button');
      item.type = 'button';
      item.className = 'toc-item';
      item.dataset.id = entry.id;
      item.textContent = entry.text;
      item.title = entry.text;
      item.style.paddingLeft = `${8 + (entry.level - top) * 14}px`;
      item.addEventListener('click', () => onPick(entry.id));
      return item;
    }),
  );
}

/** The last heading at or above the scroll position; `headings` are in page order. */
export function activeHeadingId(headings: { id: string; top: number }[], scrollTop: number): string | undefined {
  let active: string | undefined;
  for (const heading of headings) if (heading.top <= scrollTop + 8) active = heading.id;
  return active;
}
