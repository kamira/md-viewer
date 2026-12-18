// @vitest-environment jsdom
// What the page does about the backend's limits: large diagrams wait for the
// user, held-back images show a note, and paper says so without buttons.
import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  drawLargeDiagram,
  hooks,
  pendingCount,
  redrawFrontendDiagrams,
  relabelDiagrams,
  renderFrontendDiagrams,
  utf8Length,
  type Renderer,
} from '../diagrams';
import { errorText, setLanguage, sizeText, t } from '../i18n';
import { holdBackImages, imageIndex, relabelImages, type BlockedImage } from '../images';
// @ts-expect-error type error without @types/node package
import { readFileSync } from 'node:fs';

afterEach(() => {
  setLanguage('zh-TW');
  hooks.onDrawLarge = undefined;
});

const LIMIT = 100 * 1024;

function box(lang: string, source: string, attrs = ''): string {
  return `<div class="diagram" data-lang="${lang}"${attrs} data-state="pending"><pre class="diagram-src">${source}</pre></div>`;
}

function page(...html: string[]): HTMLElement {
  const root = document.createElement('main');
  root.innerHTML = html.join('');
  document.body.replaceChildren(root);
  return root;
}

function fakes(): { fake: Record<string, () => Promise<Renderer>>; drawn: string[] } {
  const drawn: string[] = [];
  const render: Renderer = async (src, el) => {
    drawn.push(src);
    el.innerHTML = '<svg></svg>';
  };
  return { fake: { mermaid: async () => render, vega: async () => render }, drawn };
}

const states = (root: HTMLElement) => [...root.querySelectorAll<HTMLElement>('.diagram')].map((el) => el.dataset.state);

describe('large diagrams', () => {
  it('a frontend diagram over the limit waits, and one at the limit is drawn', async () => {
    const { fake, drawn } = fakes();
    const root = page(box('mermaid', 'a'.repeat(LIMIT)), box('vega', 'b'.repeat(LIMIT + 1)));
    await renderFrontendDiagrams(root, 'light', fake, LIMIT);
    expect(states(root)).toEqual(['done', 'large']);
    expect(drawn).toEqual(['a'.repeat(LIMIT)]);
    const ask = root.querySelectorAll('.diagram')[1];
    expect(ask.querySelector('.diagram-message')!.textContent).toBe('圖表很大（101 KB），繪製時視窗可能暫時沒有回應');
    expect(ask.querySelector('button')!.textContent).toBe('仍要繪製');
  });

  it('counts the source in UTF-8 bytes, as the backend does', async () => {
    const { fake } = fakes();
    // 34,134 characters, 102,402 bytes.
    const root = page(box('mermaid', '圖'.repeat(34_134)));
    expect(utf8Length('圖'.repeat(34_134))).toBe(102_402);
    await renderFrontendDiagrams(root, 'light', fake, LIMIT);
    expect(states(root)).toEqual(['large']);
  });

  // A document's raw HTML can write a box; its source is measured all the same.
  it('measures a frontend box itself, whatever it says of its size', async () => {
    const { fake } = fakes();
    const root = page(box('mermaid', 'a'.repeat(LIMIT + 1), ' data-large="1"'), box('mermaid', 'x', ' data-large="999999"'));
    await renderFrontendDiagrams(root, 'light', fake, LIMIT);
    expect(states(root)).toEqual(['large', 'done']);
  });

  it('a backend diagram waits when the backend marked it, and only then', async () => {
    const { fake } = fakes();
    const root = page(box('d2', 'small', ' data-id="dg-0"'), box('d2', 'big', ` data-id="dg-1" data-large="${LIMIT + 1}"`));
    await renderFrontendDiagrams(root, 'light', fake, LIMIT);
    expect(states(root)).toEqual(['pending', 'large']);
    expect(root.querySelectorAll('.diagram')[1].textContent).toContain('101 KB');
    // Printing waits only for what is being drawn.
    expect(pendingCount(root)).toBe(1);
  });

  it('the button, keyboard and screen reader ready, asks the application to draw it', async () => {
    const { fake } = fakes();
    const root = page(box('mermaid', 'a'.repeat(LIMIT + 1)));
    await renderFrontendDiagrams(root, 'light', fake, LIMIT);
    const asked = vi.fn();
    hooks.onDrawLarge = asked;
    const el = root.querySelector<HTMLElement>('.diagram')!;
    const button = el.querySelector('button')!;
    expect(button.type).toBe('button');
    const message = document.getElementById(button.getAttribute('aria-describedby')!);
    expect(message?.textContent).toContain('圖表很大');
    button.click();
    expect(asked).toHaveBeenCalledWith(root, el);
  });

  it('draws a frontend one once asked, and does not ask again on a redraw', async () => {
    const { fake, drawn } = fakes();
    const root = page(box('mermaid', 'a'.repeat(LIMIT + 1)));
    await renderFrontendDiagrams(root, 'light', fake, LIMIT);
    await redrawFrontendDiagrams(root, 'dark', fake);
    expect(drawn).toEqual([]);
    expect(states(root)).toEqual(['large']);
    const el = root.querySelector<HTMLElement>('.diagram')!;
    await drawLargeDiagram(el, 'light', fake);
    expect(drawn).toHaveLength(1);
    expect(states(root)).toEqual(['done']);
    // Asked once: a new theme draws it again.
    await redrawFrontendDiagrams(root, 'dark', fake);
    expect(drawn).toHaveLength(2);
  });

  // Raw HTML can write a box that never waited, so was never measured: in a
  // new theme, or for paper, it must not be drawn either.
  it('does not draw a box the document wrote as already drawn, failed or skipped', async () => {
    const { fake, drawn } = fakes();
    const fake_ = (state: string, source: string) =>
      `<div class="diagram" data-lang="vega" data-state="${state}"><pre class="diagram-src">${source}</pre></div>`;
    const root = page(
      fake_('done', 'b'.repeat(LIMIT * 2)),
      fake_('error', 'c'.repeat(LIMIT * 2)),
      fake_('skipped', 'd'.repeat(LIMIT * 2)),
      fake_('done', 'small'),
      box('mermaid', 'mine'),
    );
    await renderFrontendDiagrams(root, 'light', fake, LIMIT);
    expect(drawn).toEqual(['mine']);
    await redrawFrontendDiagrams(root, 'dark', fake);
    await redrawFrontendDiagrams(root, 'light', fake);
    expect(drawn).toEqual(['mine', 'mine', 'mine']);
  });

  it('a backend one waits for its result once asked', async () => {
    const { fake } = fakes();
    const root = page(box('d2', 'big', ` data-id="dg-0" data-large="${LIMIT + 1}"`));
    await renderFrontendDiagrams(root, 'light', fake, LIMIT);
    await drawLargeDiagram(root.querySelector<HTMLElement>('.diagram')!, 'light', fake);
    expect(states(root)).toEqual(['pending']);
    expect(root.textContent).toContain('D2 圖繪製中…');
  });

  it('says it again in English, keeping the focus on its button', async () => {
    const { fake } = fakes();
    const root = page(box('mermaid', 'a'.repeat(LIMIT + 1)));
    await renderFrontendDiagrams(root, 'light', fake, LIMIT);
    root.querySelector('button')!.focus();
    setLanguage('en');
    relabelDiagrams(root);
    const el = root.querySelector('.diagram')!;
    expect(el.querySelector('.diagram-message')!.textContent).toBe(
      'Large diagram (101 KB); the window may stop responding while it is drawn',
    );
    expect(el.querySelector('button')!.textContent).toBe('Draw anyway');
    expect(document.activeElement).toBe(el.querySelector('button'));
    expect(el.querySelector<HTMLElement>('.diagram-large')!.dataset.printNote).toBe('Large diagram (101 KB); not drawn');
  });
});

const URL0 = 'http://mdimg.localhost/1/abc123/0';
const URL1 = 'http://mdimg.localhost/1/abc123/1';
const GB = 1024 ** 3;

function template(html: string): DocumentFragment {
  const el = document.createElement('template');
  el.innerHTML = html;
  return el.content;
}

describe('held-back images', () => {
  it('reads the index from the backend’s image URLs only', () => {
    expect(imageIndex(URL1)).toBe(1);
    expect(imageIndex('mdimg://localhost/3/ff/12')).toBe(12);
    for (const src of [null, '', 'a.png', 'https://example.com/1/ab/0', 'http://mdimg.localhost/1/0', `${URL0}?x`]) {
      expect(imageIndex(src), String(src)).toBeUndefined();
    }
  });

  it('puts a note in place of each held-back image, and leaves the others', () => {
    const content = template(`<p><img src="${URL0}" alt="big"> <img src="${URL1}" alt="ok"></p>`);
    const blocked: BlockedImage[] = [{ index: 0, bytes: 1.2 * GB, reason: 'tooLarge' }];
    holdBackImages(content, blocked, async () => true);
    const imgs = [...content.querySelectorAll('img')];
    expect(imgs.map((img) => img.alt)).toEqual(['ok']);
    const note = content.querySelector('.image-held')!;
    expect(note.querySelector('.image-held-text')!.textContent).toBe('圖片太大（1.2 GB），未載入');
    expect(note.querySelector('button')!.textContent).toBe('仍要載入');
  });

  it('says when it is the total that is too large', () => {
    const content = template(`<img src="${URL0}">`);
    holdBackImages(content, [{ index: 0, bytes: 2048, reason: 'totalTooLarge' }], async () => true);
    expect(content.querySelector('.image-held-text')!.textContent).toBe('文件的圖片總量太大，這張圖片（2 KB）未載入');
  });

  it('says the pixels when it is the decoded size that is too large', () => {
    const content = template(`<img src="${URL0}"><img src="${URL1}">`);
    const dimensions = { width: 30000, height: 20000 };
    holdBackImages(
      content,
      [
        { index: 0, bytes: 3 * 1024 ** 2, dimensions, reason: 'tooManyPixels' },
        { index: 1, bytes: 2048, dimensions: { width: 9000, height: 9000 }, reason: 'totalTooManyPixels' },
      ],
      async () => true,
    );
    const texts = [...content.querySelectorAll('.image-held-text')].map((text) => text.textContent);
    expect(texts).toEqual([
      '圖片太大（30,000 × 20,000 像素），未載入',
      '文件的圖片解碼後總量太大，這張圖片（9,000 × 9,000 像素）未載入',
    ]);
    const root = page('');
    root.append(content);
    setLanguage('en');
    relabelImages(root);
    expect(root.querySelector('.image-held-text')!.textContent).toBe(
      'Image too large (30,000 × 20,000 pixels); not loaded',
    );
  });

  it('says when the size could not be read', () => {
    const root = page('');
    const content = template(`<img src="${URL0}">`);
    holdBackImages(content, [{ index: 0, bytes: 3 * 1024 ** 2, dimensions: null, reason: 'unknownSize' }], async () => true);
    root.append(content);
    expect(root.querySelector('.image-held-text')!.textContent).toBe('無法確認這張圖片的寬高，未載入');
    expect(root.querySelector('button')!.textContent).toBe('仍要載入');
    setLanguage('en');
    relabelImages(root);
    expect(root.querySelector('.image-held-text')!.textContent).toBe(
      'Could not tell this image’s width and height; not loaded',
    );
  });

  it('loads the image once the backend agrees, and not before', async () => {
    const root = page('');
    const content = template(`<img src="${URL0}" alt="big" width="40">`);
    let agree!: (ok: boolean) => void;
    const load = vi.fn(() => new Promise<boolean>((resolve) => (agree = resolve)));
    holdBackImages(content, [{ index: 0, bytes: 60 * 1024 ** 2, reason: 'tooLarge' }], load);
    root.append(content);
    expect(root.querySelector('img')).toBeNull();
    const button = root.querySelector('button')!;
    expect(button.type).toBe('button');
    expect(document.getElementById(button.getAttribute('aria-describedby')!)?.textContent).toBe('圖片太大（60.0 MB），未載入');
    button.click();
    expect(load).toHaveBeenCalledWith(0);
    expect(button.disabled).toBe(true);
    agree(true);
    await new Promise((r) => setTimeout(r, 0));
    const img = root.querySelector('img')!;
    expect(img.getAttribute('src')).toBe(URL0);
    expect(img.alt).toBe('big');
    expect(img.getAttribute('width')).toBe('40');
    expect(root.querySelector('.image-held')).toBeNull();
  });

  it('keeps the note when the backend refuses', async () => {
    const root = page('');
    const content = template(`<img src="${URL0}">`);
    holdBackImages(content, [{ index: 0, bytes: 1, reason: 'tooLarge' }], async () => false);
    root.append(content);
    const button = root.querySelector('button')!;
    button.click();
    await new Promise((r) => setTimeout(r, 0));
    expect(root.querySelector('img')).toBeNull();
    expect(button.disabled).toBe(false);
  });

  it('says it again in English', () => {
    const root = page('');
    const content = template(`<img src="${URL0}">`);
    holdBackImages(content, [{ index: 0, bytes: 1.2 * GB, reason: 'tooLarge' }], async () => true);
    root.append(content);
    setLanguage('en');
    relabelImages(root);
    expect(root.querySelector('.image-held-text')!.textContent).toBe('Image too large (1.2 GB); not loaded');
    expect(root.querySelector('button')!.textContent).toBe('Load anyway');
  });
});

describe('words for the limits', () => {
  it('sizes read as people say them', () => {
    expect(sizeText(1)).toBe('1 KB');
    expect(sizeText(100 * 1024 + 1)).toBe('101 KB');
    expect(sizeText(50 * 1024 ** 2 + 1)).toBe('50.0 MB');
    expect(sizeText(1.2 * GB)).toBe('1.2 GB');
    expect(sizeText(3 * 1024 ** 2, 'KB')).toBe('3,072 KB');
  });

  it('the too-deep message, in both languages', () => {
    expect(t('tooDeep', { n: '200,000' })).toBe('此文件巢狀層數異常深（200,000 層），開啟可能讓程式長時間沒有回應。');
    expect(t('showPlain')).toBe('以純文字顯示');
    expect(errorText({ code: 'tooDeep', depth: 600 })).toContain('（600 層）');
    expect(errorText({ code: 'outdated' })).toBe('畫面上的文件已變更');
    setLanguage('en');
    expect(t('tooDeep', { n: '600' })).toBe(
      'This document nests unusually deeply (600 levels). Opening it could leave the application unresponsive for a long time.',
    );
    expect(t('showPlain')).toBe('Show as plain text');
    expect(errorText({ code: 'outdated' })).toBe('The document on screen changed');
  });

  it('the too-large message, in both languages', () => {
    // No count: a document can be too large with few elements and long attributes.
    expect(t('tooLarge')).toBe('此文件的結構異常龐大，開啟可能讓程式長時間沒有回應或用光記憶體。');
    expect(errorText({ code: 'tooLarge', elements: 70000 })).toBe('此文件的結構異常龐大，開啟可能讓程式長時間沒有回應或用光記憶體。');
    setLanguage('en');
    expect(t('tooLarge')).toBe(
      'This document’s structure is unusually large. Opening it could leave the application unresponsive or out of memory.',
    );
    expect(errorText({ code: 'tooLarge', elements: 70000 })).toBe(
      'This document’s structure is unusually large. Opening it could leave the application unresponsive or out of memory.',
    );
  });
});

describe('on paper', () => {
  const rules = (readFileSync('src/styles/print.css', 'utf8') as string).replace(/\s+/g, ' ');

  it('a large diagram shows its note instead of its question and button', () => {
    expect(rules).toContain(':is(.diagram-consent, .diagram-large) > * { display: none !important; }');
    expect(rules).toContain(':is(.diagram-consent, .diagram-large)::before { content: attr(data-print-note); }');
    expect(rules).toContain('.markdown-body .diagram button { display: none; }');
  });

  it('a held-back image shows its note without the button', () => {
    expect(rules).toContain('.markdown-body .image-held button { display: none; }');
    expect(rules).not.toMatch(/\.image-held-text[^}]*display: none/);
  });
});
