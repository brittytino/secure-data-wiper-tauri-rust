#![cfg_attr(all(not(debug_assertions), windows), windows_subsystem = "windows")]

use chrono::Utc;
use lastwrite_engine::cert::{self, Signed};
use lastwrite_engine::files::{self, Survey, Volume};
use lastwrite_engine::{pdf, platform, worker, Drive, Job};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

#[derive(Default)]
struct Running {
    busy: AtomicBool,
    cancel: AtomicBool,
}

type Reply<T> = Result<T, String>;
fn say(e: impl Into<anyhow::Error>) -> String {
    format!("{:#}", e.into())
}
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> anyhow::Result<T> + Send + 'static) -> Reply<T> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(say)?.map_err(say)
}

fn data_dir(app: &AppHandle) -> anyhow::Result<PathBuf> {
    Ok(app.path().app_data_dir()?)
}
fn report_file(app: &AppHandle, id: &str) -> anyhow::Result<PathBuf> {
    // The id comes from the page, so do not let it name any other file
    anyhow::ensure!(id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'), "Not a report number");
    Ok(data_dir(app)?.join("reports").join(format!("{id}.json")))
}

#[derive(Serialize)]
struct Checked {
    signed: Signed,
    key: String,
    /// Made by this installation
    ours: bool,
}
fn check(app: &AppHandle, text: &str) -> anyhow::Result<Checked> {
    let signed = cert::verify(text)?;
    let ours = cert::load_key(&data_dir(app)?.join("signing.key"))?;
    let ours = cert::fingerprint_of(&ours)?;
    let key = cert::fingerprint(&signed.public_key)?;
    Ok(Checked { ours: ours == key, signed, key })
}

#[tauri::command]
async fn list_drives() -> Reply<Vec<Drive>> {
    blocking(platform::list_drives).await
}

#[tauri::command]
async fn list_volumes() -> Reply<Vec<Volume>> {
    blocking(|| Ok(files::list_volumes())).await
}

#[tauri::command]
async fn survey(paths: Vec<String>) -> Reply<Survey> {
    blocking(move || Ok(files::survey(&paths))).await
}

/// Runs a job to its end and returns the signed report, whatever the result.
#[tauri::command]
async fn start(app: AppHandle, job: Job) -> Reply<Checked> {
    let running = app.state::<Running>();
    if running.busy.swap(true, Ordering::SeqCst) {
        return Err("Another erase is still running.".into());
    }
    running.cancel.store(false, Ordering::SeqCst);
    let a = app.clone();
    let result = blocking(move || {
        // Before anything is destroyed, make sure a report can be made
        let key = cert::load_key(&data_dir(&a)?.join("signing.key"))?;
        std::fs::create_dir_all(data_dir(&a)?.join("reports"))?;
        let running = a.state::<Running>();
        let started = Utc::now();
        let mut sink = |p| {
            let _ = a.emit("progress", p);
        };
        let outcome = match &job {
            Job::Drive { .. } => worker::run_elevated(&job, &mut sink, &running.cancel)?,
            _ => lastwrite_engine::run(&job, &mut sink, &running.cancel)?,
        };
        let signed = cert::sign(cert::build(&job, &outcome, started, Utc::now())?, &key)?;
        let text = serde_json::to_string_pretty(&signed)?;
        std::fs::write(report_file(&a, &signed.report.id)?, &text)?;
        check(&a, &text)
    })
    .await;
    running.busy.store(false, Ordering::SeqCst);
    result
}

#[tauri::command]
fn cancel(running: State<Running>) {
    running.cancel.store(true, Ordering::SeqCst);
}

#[tauri::command]
async fn list_reports(app: AppHandle) -> Reply<Vec<Checked>> {
    blocking(move || {
        let Ok(dir) = std::fs::read_dir(data_dir(&app)?.join("reports")) else { return Ok(vec![]) };
        let mut v: Vec<Checked> = dir
            .flatten()
            .filter_map(|f| std::fs::read_to_string(f.path()).ok())
            .filter_map(|t| check(&app, &t).ok())
            .collect();
        v.sort_by(|a, b| b.signed.report.finished_at.cmp(&a.signed.report.finished_at));
        Ok(v)
    })
    .await
}

#[tauri::command]
async fn verify_file(app: AppHandle, path: String) -> Reply<Checked> {
    blocking(move || {
        anyhow::ensure!(std::fs::metadata(&path)?.len() < 1_000_000, "This is not a Lastwrite report.");
        check(&app, &String::from_utf8_lossy(&std::fs::read(path)?))
    })
    .await
}

/// Saves a report where the person chooses, and shows it in the file manager.
/// Returns false if they closed the dialog.
#[tauri::command]
async fn save_report(app: AppHandle, id: String, format: String) -> Reply<bool> {
    blocking(move || {
        let text = std::fs::read_to_string(report_file(&app, &id)?)?;
        let (bytes, ext, name) = match format.as_str() {
            "pdf" => (pdf::render(&cert::verify(&text)?)?, "pdf", "PDF"),
            _ => (text.into_bytes(), "json", "Signed report"),
        };
        let picked = app.dialog().file()
            .set_file_name(format!("Lastwrite {id}.{ext}"))
            .add_filter(name, &[ext])
            .blocking_save_file();
        let Some(to) = picked else { return Ok(false) };
        let to = to.into_path()?;
        std::fs::write(&to, bytes)?;
        let _ = app.opener().reveal_item_in_dir(&to);
        Ok(true)
    })
    .await
}

fn main() {
    // A second copy of the program, started with administrator rights, does
    // the drive erasing and never opens a window
    if worker::intercept() {
        return;
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(Running::default())
        .invoke_handler(tauri::generate_handler![
            list_drives, list_volumes, survey, start, cancel, list_reports, verify_file, save_report
        ])
        .on_window_event(|w, e| {
            if let WindowEvent::CloseRequested { api, .. } = e {
                if w.state::<Running>().busy.load(Ordering::SeqCst) {
                    api.prevent_close();
                    let _ = w.emit("close-blocked", ());
                }
            }
        })
        .run(tauri::generate_context!())
        .expect("Lastwrite could not start");
}
