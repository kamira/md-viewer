import embed from 'vega-embed';
import { expressionInterpreter } from 'vega-interpreter';
import type { Renderer } from '../diagrams';

function renderer(mode: 'vega' | 'vega-lite'): Renderer {
  return async (src, el, theme) => {
    const spec: unknown = JSON.parse(src);
    // vega-embed would take a string for the URL of a spec.
    if (typeof spec !== 'object' || spec === null || Array.isArray(spec)) {
      throw new Error('規格必須是 JSON 物件');
    }
    await embed(el, spec as Parameters<typeof embed>[1], {
      actions: false,
      renderer: 'svg',
      mode,
      theme: theme === 'dark' ? 'dark' : undefined,
      // The CSP forbids `unsafe-eval`: interpret expressions instead.
      ast: true,
      expr: expressionInterpreter,
    });
  };
}

export const vega = renderer('vega');
export const vegaLite = renderer('vega-lite');
