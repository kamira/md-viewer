// WaveDrom ships no types.
declare module 'wavedrom' {
  export const waveSkin: Record<string, unknown>;
  export function renderAny(index: number, source: unknown, waveSkin: unknown): unknown[];
  export const onml: { stringify(tree: unknown[]): string };
}

declare module 'wavedrom/skins/dark.js' {
  const skin: { dark: unknown };
  export default skin;
}
