<p align="center"><img src="src-tauri/icons/128x128.png" width="96" height="96" alt="md-viewer 圖示"></p>

# md-viewer

輕量、完全離線的唯讀 Markdown 檢視器，用 Rust（Tauri 2）打造。雙擊 `.md` 就能開啟，支援多種圖表語法與 LaTeX 數學式，可以直接列印或匯出 PDF。

## 安裝

到 [GitHub Releases](https://github.com/kamira/md-viewer/releases) 下載 `md-viewer_<版本>_x64-setup.exe` 執行。

> 🚧 **開發中**：第一個版本尚未發佈，在那之前 Releases 頁面是空的。要先試用請參考下方的「開發」。

- 安裝在目前使用者帳號下，**不需要系統管理員權限**。
- 安裝時會註冊 `.md` 與 `.markdown` 的檔案關聯。
- 安裝檔**沒有程式碼簽章**，Windows SmartScreen 會出現警告。確認檔案是從本專案的 Releases 下載的之後，按「其他資訊」→「仍要執行」。
- 需要 WebView2（Windows 11 已內建）。

## 功能

- **開啟檔案**：檔案關聯、命令列參數、拖放到視窗，或工具列的「開啟」
- **一般 Markdown**：GFM（表格、任務清單、刪除線、自動連結、註腳）、程式碼語法上色、相對路徑圖片
- **數學式**：KaTeX，支援 `$…$`、`$$…$$` 與 ` ```math ` 區塊
- **圖表**（用 fenced code block 的語言標籤辨識，不分大小寫）：

  | 語言標籤 | 繪製方式 | 需要另外安裝 |
  |---|---|---|
  | `mermaid` | mermaid.js | — |
  | `vega`、`vega-lite` | vega-embed（只能用寫在文件裡的資料） | — |
  | `wavedrom` | WaveDrom | — |
  | `dot`、`graphviz` | viz.js（WebAssembly） | — |
  | `pikchr` | Pikchr（內建於程式） | — |
  | `plantuml`、`puml` | PlantUML | Java + `plantuml.jar` |
  | `d2` | D2 | `d2` |
  | `tikz` | xelatex（或 latex）+ dvisvgm | TeX Live 或 MiKTeX |

- **閱讀體驗**：可收合、可調寬度的左側目錄（捲動時高亮目前章節）、淺色／深色／跟隨系統主題、存檔後自動重新整理並保留捲動位置、文件間的連結可以上一頁／下一頁
- **列印與 PDF**：列印走系統列印對話框；匯出 PDF 直接存檔（Windows 使用 WebView2，圖表不會跨頁切開）

每種語法的範例在 [samples/showcase.md](samples/showcase.md)，用 md-viewer 開啟就能看到效果。

## 快捷鍵

| 按鍵 | 動作 |
|---|---|
| Ctrl+O | 開啟檔案 |
| Alt+←／Alt+→、滑鼠側鍵 | 上一頁／下一頁 |
| F5、Ctrl+R | 重新讀取目前的檔案 |
| Ctrl+P | 列印 |
| Ctrl+Shift+E | 匯出 PDF |

## 外部工具（選用）

PlantUML、D2 和 TeX **要自己另外安裝**，只有用到對應的圖表時才需要。缺少工具時，該張圖的位置會顯示安裝提示，其餘內容照常顯示。

- **PlantUML**：安裝 Java，下載 `plantuml.jar`，在設定檔指定 `tools.plantuml_jar`，或設定環境變數 `PLANTUML_JAR`。Java 依序找設定檔、`JAVA_HOME`、`PATH`。
- **D2**：從 [d2lang.com](https://d2lang.com) 安裝，放在 `PATH` 或在設定檔指定 `tools.d2`。
- **TikZ**：安裝 TeX Live 或 MiKTeX（需含 `xelatex` 與 `dvisvgm`），放在 `PATH` 或在設定檔指定。使用 xelatex 時支援中文標籤；只有 `latex` 時不支援中文。

## 設定檔

位置：`%APPDATA%\md-viewer\settings.json`。缺少工具的提示框裡有「開啟設定檔」按鈕。沒寫的欄位用預設值。

```json
{
  "theme": "system",
  "tools": {
    "java": null,
    "plantuml_jar": "C:\\tools\\plantuml.jar",
    "d2": null,
    "xelatex": null,
    "latex": null,
    "dvisvgm": null
  },
  "plantuml_layout": "smetana",
  "tikz_cjk_font": "Microsoft JhengHei",
  "diagram_timeout_secs": 15
}
```

| 欄位 | 說明 |
|---|---|
| `theme` | `system`、`light` 或 `dark` |
| `tools.*` | 各外部工具的完整路徑；`null` 表示自動尋找 |
| `plantuml_layout` | PlantUML 排版引擎，預設 `smetana`（不需要 GraphViz）；空字串表示用 PlantUML 自己的預設 |
| `tikz_cjk_font` | TikZ 中文標籤的字型 |
| `diagram_timeout_secs` | 外部工具每次執行的時間上限（秒） |
| `toc_width`、`toc_visible` | 目錄的寬度與是否顯示 |
| `recent_files` | 最近開啟的檔案（程式自動記錄，最多 10 個） |
| `tikz_trusted_docs` | 按過「這份文件一律允許」的文件；刪掉某一項就會重新詢問 |

## 安全與隱私

- **程式本身不發出任何網路請求**，圖表也不會抓取遠端資源：所有 JS 函式庫都打包在程式裡，PlantUML、D2、TikZ 只呼叫你電腦上的工具。例外是你同意執行的 TikZ：TeX 在限制檔案存取的設定下執行，但文件仍可能嘗試連到網路路徑，所以需要你同意。
- 文件中的 `<script>`、事件屬性與 `javascript:` 連結都會被移除。
- PlantUML 以 ALLOWLIST 安全模式執行（禁止從網址 include）。
- **TikZ 預設不執行**。TeX 是完整的程式語言，可能讀取檔案或連到網路路徑，所以每份文件都要你同意（「執行一次」、「這份文件一律允許」或「不要」）。另外有指令允許清單，但它只是盡力而為的第二層防護，**同意提示才是安全邊界**：只對你信任的文件按同意。LaTeX 一律關閉 shell-escape。

## 已知限制

- 直接寫 HTML `<img>` 引用本機圖片不會顯示，請改用 Markdown 語法 `![](路徑)`。
- TikZ 要同意後才會繪製，而且允許清單只放行已知的寫法，下列常見寫法會被拒絕：
  - 英文單字 `table`、`file`、`image`、`graphics`、`external`、`pic`、`pics`：出現在任何地方都不行，節點文字裡也一樣。
  - 清單以外的指令，例如 `\usepackage`（`tikz`、`pgfplots` 已預先載入）、`\tikzstyle`、`\newcommand`、`\def`、`\definecolor`、`\addlegendentry`。
  - `tikzpicture`、`scope`、`axis`、`pgfonlayer` 以外的環境。
  - 註解（`%`）、`#`（含帶參數的 style）、`^^`、`//`、巨集之間用 `/` 做除法。
  - `[…]` 選項裡的大部分巨集（字型大小、`$…$` 數學式、座標算式裡的變數除外）。
  - `\foreach` 變數名稱不是 `x y z n m p q s a e f g h w`，或清單值不是單純的數字或單字（不能放座標、`red!50`）。
- TikZ 需要 TeX Live 或 MiKTeX 與 dvisvgm；CI 沒有用真正的 TeX 驗證過這條路徑。
- 設定檔壞掉時會改用預設值；程式下次寫入前先把原內容備份成 `settings.json.bad`（只保留一份備份）。
- 文件裡指向其他本機檔案的連結，只有常見的文件與媒體類型（文字、PDF、圖片、影音、Office、壓縮檔等）會直接開啟，其他只在資料夾中顯示。非本機磁碟（例如網路分享）上的檔案不開啟。
- PlantUML、D2、TeX 不隨程式附帶；程式不會替你下載。

## 平台

第一版以 Windows 10/11 為主。macOS 與 Linux 可以建置，但「匯出 PDF」會改用系統列印對話框。

## 開發

```
npm ci
npm test
cargo test --manifest-path src-tauri/Cargo.toml
npm run tauri dev
```

推送 `v*` 標籤時，GitHub Actions 會建置安裝檔並建立 Release（打標籤前要先更新 `src-tauri/tauri.conf.json` 的版本號）。

設計文件：[docs/superpowers/specs/2026-12-14-md-viewer-design.md](docs/superpowers/specs/2026-12-14-md-viewer-design.md)

## 授權

MIT
