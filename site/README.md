# site/

The GitHub Pages site for md-viewer: `index.html` (繁體中文), `en/index.html` (English), one shared `style.css`, and `favicon.svg` (a copy of `src-tauri/icons/icon.svg`).

Hand-written static HTML and CSS: no build step, no JavaScript, no CDN, web fonts or analytics. Light and dark follow `prefers-color-scheme`.

- Preview locally: open `site/index.html` in a browser, or run `python -m http.server -d site 8000` and open http://localhost:8000/.
- Deployed by `.github/workflows/pages.yml` when a change under `site/` reaches `main`.
- Both pages say the same thing: change them together.
- Screenshots are in `site/img/`, taken from the app itself at 1100×800 (scaled 1.5–2× for sharpness). The hero uses `main-zh-*` / `main-en-*` in a `<picture>`, which swaps light and dark with the system theme. The English page uses its own `*-en` images, taken with the English interface and English sample documents; `dark-en.png` is shared. Feature cards crop their images to 16:10 from the top left. Every `<img>` has `width`, `height` and alt text in the page's language; keep both pages in step.
- To retake them without touching an installed md-viewer, build a copy with a different `identifier` in `tauri.conf.json` and a different settings folder in `settings.rs`, and don't commit either change. The single-instance lock, WebView2 data and settings then stay separate. Start that copy with `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=<port>` and capture the WebView with the DevTools protocol (`Page.captureScreenshot`).
