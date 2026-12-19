//! The Studio owns its session. No Studio secrets are passed to the desktop app.
use std::time::Duration;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

pub const LABEL: &str = "makria-studio";

fn origin() -> Result<url::Url, String> {
    let port = std::env::var("MAKRIA_DESKTOP_PORT")
        .unwrap_or_else(|_| "8181".into())
        .parse::<u16>()
        .map_err(|_| "Invalid Makria port")?;
    url::Url::parse(&format!("http://127.0.0.1:{port}/")).map_err(|e| e.to_string())
}

fn check(url: &url::Url) -> bool {
    let Ok(response) = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(2))
        .redirects(0)
        .build()
        .get(&format!("{url}api/v1/ready"))
        .call()
    else {
        return false;
    };
    response.status() == 200
        && response
            .into_string()
            .ok()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            == Some(serde_json::json!({"service":"makria-studio","protocol":1}))
}

#[tauri::command]
pub async fn makria_ready() -> Result<bool, String> {
    let url = origin()?;
    tauri::async_runtime::spawn_blocking(move || check(&url))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn makria_open(app: AppHandle) -> Result<(), String> {
    if !makria_ready().await? {
        return Err("Start the local Makria Studio server and retry.".into());
    }
    if let Some(window) = app.get_webview_window(LABEL) {
        window.show().map_err(|e| e.to_string())?;
        window.unminimize().map_err(|e| e.to_string())?;
        return window.set_focus().map_err(|e| e.to_string());
    }
    let url = origin()?;
    let allowed = url.origin();
    WebviewWindowBuilder::new(&app, LABEL, WebviewUrl::External(url))
        .title("Makria · Game Studio")
        .inner_size(1160.0, 760.0)
        .min_inner_size(650.0, 480.0)
        .on_navigation(move |next| next.origin() == allowed)
        .on_page_load(|_, payload| {
            #[cfg(debug_assertions)]
            if payload.event() == tauri::webview::PageLoadEvent::Finished {
                eprintln!("Makria Studio window loaded");
            }
        })
        .build()
        .map_err(|e| e.to_string())?;
    Ok(())
}
