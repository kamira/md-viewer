import { instance } from '@viz-js/viz';
import type { Renderer } from '../diagrams';

// The WebAssembly is inside the package, so nothing is fetched.
let viz: ReturnType<typeof instance> | undefined;

const render: Renderer = async (src, el) => {
  viz ??= instance();
  el.replaceChildren((await viz).renderSVGElement(src));
};

export default render;
