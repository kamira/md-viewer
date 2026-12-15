//! Writing the page to a PDF file, with WebView2's own `PrintToPdf`.

use std::path::Path;
use std::time::Duration;

use tauri::WebviewWindow;
use tokio::sync::oneshot;

const FAILED: &str = "PDF 匯出失敗";

/// Waits for the webview to say whether the file was written.
#[cfg_attr(not(windows), allow(dead_code))]
async fn completion(result: oneshot::Receiver<bool>, limit: Duration) -> Result<(), String> {
    match tokio::time::timeout(limit, result).await {
        Ok(Ok(true)) => Ok(()),
        // An error here: the handler was dropped without being called.
        Ok(_) => Err(FAILED.into()),
        Err(_) => Err("PDF 匯出逾時".into()),
    }
}

/// Without WebView2 there is nothing to write with; the page prints instead.
#[cfg(not(windows))]
pub async fn export(_window: &WebviewWindow, _out_path: &Path) -> Result<(), String> {
    Err("unsupported".into())
}

#[cfg(windows)]
pub async fn export(window: &WebviewWindow, out_path: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;

    let out: Vec<u16> = out_path.as_os_str().encode_wide().chain([0]).collect();
    let (done, result) = oneshot::channel();
    // Runs on the webview's thread, where its COM objects live. The handler is
    // called on that thread too, so nothing there may wait for it.
    window
        .with_webview(move |webview| {
            // On failure `done` is dropped, which `completion` reports.
            if let Err(e) = start(&webview, &out, done) {
                eprintln!("cannot start the PDF export: {e}");
            }
        })
        .map_err(|_| FAILED.to_string())?;
    completion(result, Duration::from_secs(60)).await
}

/// Asks for the page on A4 paper, with backgrounds and 0.4 inch margins.
#[cfg(windows)]
fn start(
    webview: &tauri::webview::PlatformWebview,
    out: &[u16],
    done: oneshot::Sender<bool>,
) -> windows_core::Result<()> {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_7, ICoreWebView2Environment6,
    };
    use webview2_com::PrintToPdfCompletedHandler;
    use windows_core::{Interface, PCWSTR};

    // SAFETY: called on the webview's thread, and `out` ends in a zero and
    // outlives the call, which copies it.
    unsafe {
        let page = webview
            .controller()
            .CoreWebView2()?
            .cast::<ICoreWebView2_7>()?;
        let settings = webview
            .environment()
            .cast::<ICoreWebView2Environment6>()?
            .CreatePrintSettings()?;
        settings.SetPageWidth(8.27)?;
        settings.SetPageHeight(11.69)?;
        settings.SetMarginTop(0.4)?;
        settings.SetMarginBottom(0.4)?;
        settings.SetMarginLeft(0.4)?;
        settings.SetMarginRight(0.4)?;
        settings.SetShouldPrintBackgrounds(true)?;
        let handler = PrintToPdfCompletedHandler::create(Box::new(move |status, written| {
            // Nobody listens any more after a timeout.
            let _ = done.send(status.is_ok() && written);
            Ok(())
        }));
        page.PrintToPdf(PCWSTR(out.as_ptr()), &settings, &handler)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use tauri::async_runtime::block_on;

    const SOON: Duration = Duration::from_millis(20);

    #[test]
    fn a_finished_export_is_reported_as_it_went() {
        for (success, expected) in [(true, Ok(())), (false, Err("PDF 匯出失敗".to_string()))] {
            let (done, result) = oneshot::channel();
            done.send(success).unwrap();
            assert_eq!(block_on(completion(result, SOON)), expected);
        }
    }

    #[test]
    fn an_export_that_never_started_failed() {
        let (done, result) = oneshot::channel::<bool>();
        drop(done);
        assert_eq!(
            block_on(completion(result, SOON)),
            Err("PDF 匯出失敗".into())
        );
    }

    #[test]
    fn an_export_that_never_finishes_times_out() {
        let (_done, result) = oneshot::channel::<bool>();
        assert_eq!(
            block_on(completion(result, SOON)),
            Err("PDF 匯出逾時".into())
        );
    }
}
