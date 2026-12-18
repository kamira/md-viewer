# site/

The GitHub Pages site for md-viewer: `index.html` (繁體中文), `en/index.html` (English), one shared `style.css`, and `favicon.svg` (a copy of `src-tauri/icons/icon.svg`).

Hand-written static HTML and CSS: no build step, no JavaScript, no CDN, web fonts or analytics. Light and dark follow `prefers-color-scheme`.

- Preview locally: open `site/index.html` in a browser, or run `python -m http.server -d site 8000` and open http://localhost:8000/.
- Deployed by `.github/workflows/pages.yml` when a change under `site/` reaches `main`.
- Both pages say the same thing: change them together.
- Screenshots go in `site/img/` (PNG or WebP, with `width`/`height` and alt text). Until they are taken, the pages show dashed boxes labelled 「截圖待補」/ "Screenshot to come".
