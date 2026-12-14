import mermaid from 'mermaid';
import type { Renderer } from '../diagrams';

let drawings = 0;

const render: Renderer = async (src, el, theme) => {
  mermaid.initialize({
    startOnLoad: false,
    securityLevel: 'strict',
    theme: theme === 'dark' ? 'dark' : 'default',
    // A failure is shown by our own box, not by a drawing left in the body.
    suppressErrorRendering: true,
  });
  const { svg } = await mermaid.render(`mermaid-${drawings++}`, src);
  el.innerHTML = svg;
};

export default render;
