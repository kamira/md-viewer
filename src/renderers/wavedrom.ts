// WaveJSON is usually written as a JavaScript literal; WaveDrom itself uses
// `eval`, which the CSP forbids.
import JSON5 from 'json5';
import { onml, renderAny, waveSkin } from 'wavedrom';
import darkSkin from 'wavedrom/skins/dark.js';
import type { Renderer } from '../diagrams';

const skins = { light: waveSkin, dark: { default: darkSkin.dark } };

let drawings = 0;

const render: Renderer = async (src, el, theme) => {
  const source = JSON5.parse(src);
  if (!source?.signal && !source?.assign && !source?.reg) {
    throw new Error('WaveJSON 需要 signal、assign 或 reg');
  }
  // The number keeps the ids of the drawings on a page apart.
  const svg = onml.stringify(renderAny(drawings++, source, skins[theme]));
  // The skin styles bare `text`, `.error` and such, which would restyle the
  // whole page: a shadow root keeps them in. A document's own labels can add
  // styles too, so the box also stops them painting outside it.
  const host = document.createElement('div');
  host.attachShadow({ mode: 'open' }).innerHTML = svg;
  el.style.contain = 'paint';
  el.replaceChildren(host);
};

export default render;
