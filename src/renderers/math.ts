import katex from 'katex';
import 'katex/dist/katex.min.css';

/** Replaces one element comrak marked with `data-math-style`. */
export default function render(el: HTMLElement): void {
  const displayMode = el.dataset.mathStyle === 'display';
  const tex = el.textContent ?? '';
  // A ```math fence is `pre > code`; KaTeX must not inherit the code styles.
  const whole = el.tagName === 'CODE' && el.parentElement?.tagName === 'PRE' ? el.parentElement : el;
  const out = document.createElement(displayMode ? 'div' : 'span');
  katex.render(tex, out, { throwOnError: false, displayMode });
  whole.replaceWith(out);
}
