mod hardware;
mod settings;

use std::path::PathBuf;
use tauri::{Manager, State};
use tauri_plugin_dialog::{DialogExt, FilePath};

struct Database(PathBuf);

async fn background<T, F>(work: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(work).await
        .map_err(|_| "背景工作中斷，請重新嘗試。".to_string())?
        .inspect_err(|_| eprintln!("[NexaForge] local operation failed"))
}

#[tauri::command]
async fn hardware_snapshot() -> Result<hardware::Snapshot, String> {
    background(hardware::snapshot).await
}

#[tauri::command]
async fn load_settings(db: State<'_, Database>) -> Result<settings::Settings, String> {
    let path = db.0.clone();
    background(move || settings::load(&path)).await
}

#[tauri::command]
async fn save_settings(db: State<'_, Database>, settings: settings::Settings) -> Result<settings::Settings, String> {
    let path = db.0.clone();
    background(move || settings::save(&path, settings)).await
}

#[tauri::command]
async fn default_model_dir() -> Result<String, String> {
    background(|| Ok(settings::Settings::default().model_dir)).await
}

#[tauri::command]
async fn choose_folder(window: tauri::WebviewWindow, current: String) -> Result<Option<String>, String> {
    background(move || {
        let mut picker = window.dialog().file().set_parent(&window).set_title("選擇資料夾");
        // Do not pass an arbitrary typed UNC path to the Windows shell.
        let path = PathBuf::from(&current);
        if hardware::fixed_drives().iter().any(|drive| path.starts_with(drive)) && path.is_dir() {
            picker = picker.set_directory(path);
        }
        match picker.blocking_pick_folder() {
            None => Ok(None),
            Some(FilePath::Path(path)) => path.into_os_string().into_string()
                .map(Some).map_err(|_| "無法讀取所選資料夾的名稱。".into()),
            Some(_) => Err("請選擇本機資料夾。".into()),
        }
    }).await
}

fn activate_main(app: &tauri::AppHandle, testing: bool) -> tauri::Result<()> {
    // If setup is still pending, it will show the initial window itself.
    if let Some(window) = app.get_webview_window("main") {
        // A hidden smoke test must not take focus on the user's desktop.
        if testing && !window.is_visible()? {
            return Ok(());
        }
        if window.is_minimized()? {
            window.unminimize()?;
        }
        window.show()?;
        window.set_focus()?;
    }
    Ok(())
}

pub fn run() {
    let testing = std::env::var("NEXA_AUTOMATION").as_deref() == Ok("1")
        && (cfg!(debug_assertions) || std::env::args_os().any(|s| s == "--smoke-test"));
    let mut context = tauri::generate_context!();
    if testing {
        // Never notify a user's live window while running an isolated smoke test.
        context.config_mut().identifier.push_str(".smoke");
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(move |app, _, _| {
            if let Err(error) = activate_main(app, testing) {
                eprintln!("[NexaForge] 無法喚回主視窗：{error}");
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .setup(move |app| {
            let mut folder = app.path().app_local_data_dir()?;
            if testing {
                folder = folder.join("smoke-tests");
            }
            std::fs::create_dir_all(&folder)?;
            app.manage(Database(folder.join("settings.sqlite3")));
            if !testing {
                app.get_webview_window("main").ok_or("main window missing")?.show()?;
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            hardware_snapshot, load_settings, save_settings, default_model_dir, choose_folder
        ])
        .run(context)
        .expect("無法啟動 NexaForge AI");
}
