// WaveJSON is usually written as a JavaScript literal; WaveDrom itself uses
// `eval`, which the CSP forbids.
import JSON5 from 'json5';
import { onml, renderAny, waveSkin } from 'wavedrom';
import darkSkin from 'wavedrom/skins/dark.js';
import type { Renderer } from '../diagrams';
import { t } from '../i18n';

const skins = { light: waveSkin, dark: { default: darkSkin.dark } };

let drawings = 0;

// A label can be any JsonML, so only what WaveDrom's drawings and text markup
// are made of gets into the page.
const ELEMENTS = new Set(
  'svg g defs style use path rect line polyline polygon circle ellipse text tspan title desc marker'.split(' '),
);
const ATTRIBUTES = new Set(
  [
    'id class type style xmlns xmlns:xlink xml:space href xlink:href',
    'x y x1 y1 x2 y2 cx cy r rx ry dx dy d points width height viewBox overflow transform',
    'markerWidth markerHeight markerUnits refX refY orient',
    'fill fill-opacity stroke stroke-width stroke-linecap stroke-linejoin stroke-dasharray stroke-opacity opacity',
    'font-family font-size font-style font-weight letter-spacing text-anchor text-decoration',
    'dominant-baseline baseline-shift',
  ]
    .join(' ')
    .split(' '),
);
/** Anything that loads: `url()` other than `url(#…)`, `@import`, or a CSS escape hiding either. */
const EXTERNAL = /url\(\s*(?!\s|["']?#)|@import|\\/i;

function clean(element: Element): void {
  for (const { name, value } of [...element.attributes]) {
    const link = name === 'href' || name === 'xlink:href';
    const allowed = link ? element.localName === 'use' && value.startsWith('#') : !EXTERNAL.test(value);
    if (!ATTRIBUTES.has(name) || !allowed) element.removeAttribute(name);
  }
  for (const child of [...element.children]) {
    const svg = child.namespaceURI === 'http://www.w3.org/2000/svg';
    const style = child.localName === 'style' && EXTERNAL.test(child.textContent ?? '');
    if (svg && ELEMENTS.has(child.localName) && !style) clean(child);
    else child.remove();
  }
}

/** The drawing as nodes, parsed where nothing loads or runs. */
function sanitized(markup: string): Element {
  // The HTML parser, because labels may use entities such as `&nbsp;`.
  const svg = new DOMParser().parseFromString(markup, 'text/html').body.firstElementChild;
  if (svg?.localName !== 'svg') throw new Error(t('wavedromNoSvg'));
  clean(svg);
  clearSheet(svg);
  return svg;
}

/**
 * WaveDrom lays a white sheet under every drawing, whatever the skin, and the
 * dark skin's white lines vanish on it. The page's own background shows
 * through instead (white on paper, since printing draws in the light theme).
 */
function clearSheet(svg: Element): void {
  for (const rect of svg.querySelectorAll('rect')) {
    if (/fill:\s*(white|#fff\b|#ffffff)/i.test(rect.getAttribute('style') ?? '')) {
      rect.setAttribute('style', (rect.getAttribute('style') ?? '').replace(/fill:\s*(white|#fff\b|#ffffff)/gi, 'fill:none'));
    }
  }
}

const render: Renderer = async (src, el, theme) => {
  const source = JSON5.parse(src);
  if (!source?.signal && !source?.assign && !source?.reg) {
    throw new Error(t('wavedromNoSignal'));
  }
  // The number keeps the ids of the drawings on a page apart.
  const svg = onml.stringify(renderAny(drawings++, source, skins[theme]));
  // The skin styles bare `text`, `.error` and such, which would restyle the
  // whole page: a shadow root keeps them in. A document's own labels can add
  // styles too, so the box also stops them painting outside it.
  const host = document.createElement('div');
  const drawing = document.importNode(sanitized(svg), true) as SVGElement;
  // Paper cannot scroll, and no style sheet of the page reaches in here.
  drawing.style.maxWidth = '100%';
  drawing.style.height = 'auto';
  host.attachShadow({ mode: 'open' }).append(drawing);
  el.style.contain = 'paint';
  el.replaceChildren(host);
};

export default render;
