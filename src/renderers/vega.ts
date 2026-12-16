import { loader as vegaLoader } from 'vega';
import embed from 'vega-embed';
import { expressionInterpreter } from 'vega-interpreter';
import type { Renderer } from '../diagrams';
import { t } from '../i18n';

/**
 * Charts may use inline data only. An `href` mark would otherwise navigate the
 * window through a detached anchor that no link handler sees, which the CSP
 * does not stop.
 */
const refuse = () => Promise.reject(new Error(t('vegaExternalData')));
const loader = Object.assign(vegaLoader(), { load: refuse, sanitize: refuse, http: refuse, file: refuse });

function renderer(mode: 'vega' | 'vega-lite'): Renderer {
  return async (src, el, theme) => {
    const spec: unknown = JSON.parse(src);
    // vega-embed would take a string for the URL of a spec.
    if (typeof spec !== 'object' || spec === null || Array.isArray(spec)) {
      throw new Error(t('vegaNotObject'));
    }
    await embed(el, spec as Parameters<typeof embed>[1], {
      actions: false,
      // Also keeps `usermeta.embedOptions.loader` from replacing it.
      loader,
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
