#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use serde::{Deserialize, Serialize};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{Emitter, Manager};
use tauri_plugin_dialog::DialogExt;

#[cfg(target_os = "windows")]
mod windows_print;

pub struct CliFilesState(pub Mutex<Vec<String>>);

fn extract_valid_file_paths(args: &[String], cwd: Option<&Path>) -> Vec<String> {
    let mut files = Vec::new();
    for arg in args {
        let trimmed = arg.trim();
        if trimmed.is_empty() || trimmed.starts_with('-') {
            continue;
        }
        let clean_arg = trimmed.trim_matches('"').trim_matches('\'');
        let path = PathBuf::from(clean_arg);
        let resolved = if path.is_absolute() {
            path
        } else if let Some(base) = cwd {
            base.join(&path)
        } else if let Ok(base) = env::current_dir() {
            base.join(&path)
        } else {
            path
        };

        if resolved.exists() && resolved.is_file() {
            files.push(resolved.to_string_lossy().to_string());
        }
    }
    files
}

#[tauri::command]
fn get_cli_open_files(state: tauri::State<CliFilesState>) -> Vec<String> {
    if let Ok(mut files) = state.0.lock() {
        files.drain(..).collect()
    } else {
        vec![]
    }
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct SystemPrinter {
    pub name: String,
    pub is_default: bool,
    pub port_name: Option<String>,
}

#[derive(Debug, Deserialize, Default, Clone)]
pub struct PrintOptions {
    #[serde(default)]
    pub duplex: Option<String>,
    #[serde(default)]
    pub orientation: Option<String>,
    #[serde(default)]
    pub copies: Option<u32>,
}

#[derive(Debug, Deserialize)]
pub struct FileFilter {
    pub name: String,
    pub extensions: Vec<String>,
}

#[tauri::command]
async fn open_files(app: tauri::AppHandle, filters: Vec<FileFilter>) -> Result<Vec<String>, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    let mut builder = app.dialog().file();

    for filter in filters {
        let exts: Vec<&str> = filter.extensions.iter().map(|s| s.as_str()).collect();
        builder = builder.add_filter(filter.name, &exts);
    }

    builder.pick_files(move |paths| {
        let _ = tx.send(paths);
    });

    match rx.recv().map_err(|e| e.to_string())? {
        Some(paths) => {
            let mut result = Vec::new();
            for path in paths {
                let resolved_path = path.into_path().map_err(|e| e.to_string())?;
                result.push(resolved_path.display().to_string());
            }
            Ok(result)
        }
        None => Ok(vec![]),
    }
}

#[tauri::command]
async fn save_file(app: tauri::AppHandle, suggested_name: String, filters: Vec<FileFilter>) -> Result<String, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    let mut builder = app.dialog().file().set_file_name(suggested_name);

    for filter in filters {
        let exts: Vec<&str> = filter.extensions.iter().map(|s| s.as_str()).collect();
        builder = builder.add_filter(filter.name, &exts);
    }

    builder.save_file(move |path| {
        let _ = tx.send(path);
    });

    match rx.recv().map_err(|e| e.to_string())? {
        Some(path) => {
            let resolved_path = path.into_path().map_err(|e| e.to_string())?;
            Ok(resolved_path.display().to_string())
        }
        None => Err("No file selected".to_string()),
    }
}

#[tauri::command]
fn read_file(path: String) -> Result<Vec<u8>, String> {
    fs::read(&path).map_err(|e| e.to_string())
}

#[tauri::command]
fn write_file(path: String, data: Vec<u8>) -> Result<(), String> {
    fs::write(&path, data).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_temp_dir() -> String {
    env::temp_dir().display().to_string()
}

#[tauri::command]
fn open_url(url: String) -> Result<(), String> {
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return Err("Invalid URL scheme".to_string());
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        std::process::Command::new("cmd")
            .args(["/c", "start", "", &url])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(&url)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(&url)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        Err("Unsupported platform for opening URL".to_string())
    }
}

#[tauri::command]
fn get_system_printers() -> Result<Vec<SystemPrinter>, String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        let script = r#"
            [Console]::OutputEncoding = [System.Text.Encoding]::UTF8;
            $printers = Get-CimInstance Win32_Printer | Select-Object -Property Name, Default, PortName;
            if ($printers) {
                if ($printers -isnot [array]) {
                    $printers = @($printers)
                }
                ConvertTo-Json -InputObject $printers -Compress
            } else {
                "[]"
            }
        "#;
        let output = std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| e.to_string())?;

        if !output.status.success() {
            let err_str = String::from_utf8_lossy(&output.stderr);
            return Err(format!("Failed to query printers: {}", err_str));
        }

        let json_str = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if json_str.is_empty() || json_str == "null" {
            return Ok(vec![]);
        }

        #[derive(Deserialize)]
        struct RawPrinter {
            #[serde(rename = "Name")]
            name: Option<String>,
            #[serde(rename = "Default")]
            is_default: Option<bool>,
            #[serde(rename = "PortName")]
            port_name: Option<String>,
        }

        if let Ok(raw_list) = serde_json::from_str::<Vec<RawPrinter>>(&json_str) {
            let printers = raw_list
                .into_iter()
                .filter_map(|p| {
                    p.name.map(|name| SystemPrinter {
                        name,
                        is_default: p.is_default.unwrap_or(false),
                        port_name: p.port_name,
                    })
                })
                .collect();
            return Ok(printers);
        } else if let Ok(single) = serde_json::from_str::<RawPrinter>(&json_str) {
            if let Some(name) = single.name {
                return Ok(vec![SystemPrinter {
                    name,
                    is_default: single.is_default.unwrap_or(false),
                    port_name: single.port_name,
                }]);
            }
        }

        Ok(vec![])
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        let default_printer = std::process::Command::new("lpstat")
            .args(["-d"])
            .output()
            .ok()
            .and_then(|out| {
                let s = String::from_utf8_lossy(&out.stdout);
                s.split(':').nth(1).map(|n| n.trim().to_string())
            })
            .filter(|s| !s.is_empty());

        let output = std::process::Command::new("lpstat")
            .args(["-p"])
            .output()
            .map_err(|e| e.to_string())?;
        let stdout = String::from_utf8_lossy(&output.stdout);
        let mut printers = Vec::new();
        for line in stdout.lines() {
            if let Some(rest) = line.strip_prefix("printer ") {
                if let Some(name) = rest.split_whitespace().next() {
                    let is_default = default_printer
                        .as_deref()
                        .map(|def| def == name)
                        .unwrap_or(false);
                    printers.push(SystemPrinter {
                        name: name.to_string(),
                        is_default,
                        port_name: None,
                    });
                }
            }
        }
        Ok(printers)
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        Ok(vec![])
    }
}

#[tauri::command]
async fn print_pdf_file(
    data: Vec<u8>,
    printer_name: Option<String>,
    options: Option<PrintOptions>,
) -> Result<(), String> {
    let opts = options.unwrap_or_default();

    tauri::async_runtime::spawn_blocking(move || {
        #[cfg(target_os = "windows")]
        {
            let win_opts = windows_print::WindowsPrintOptions {
                duplex: opts.duplex,
                orientation: opts.orientation,
                copies: opts.copies,
            };
            windows_print::print_pdf_windows(&data, printer_name.as_deref(), &win_opts)
        }

        #[cfg(any(target_os = "macos", target_os = "linux"))]
        {
            let timestamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0);
            let temp_file_path =
                env::temp_dir().join(format!("pdfcraft_print_{}.pdf", timestamp));
            fs::write(&temp_file_path, &data).map_err(|e| e.to_string())?;

            let mut cmd = std::process::Command::new("lpr");
            if let Some(printer) = printer_name.as_deref().map(str::trim).filter(|s| !s.is_empty())
            {
                cmd.arg("-P").arg(printer);
            }
            if let Some(copies) = opts.copies {
                if copies > 1 {
                    cmd.arg("-#").arg(copies.min(999).to_string());
                }
            }
            match opts.duplex.as_deref() {
                Some("shortEdge") => {
                    cmd.args(["-o", "sides=two-sided-short-edge"]);
                }
                Some("longEdge") => {
                    cmd.args(["-o", "sides=two-sided-long-edge"]);
                }
                Some("simplex") => {
                    cmd.args(["-o", "sides=one-sided"]);
                }
                _ => {}
            }
            match opts.orientation.as_deref() {
                Some("landscape") => {
                    cmd.args(["-o", "landscape"]);
                }
                Some("portrait") => {
                    cmd.args(["-o", "portrait"]);
                }
                _ => {}
            }
            cmd.arg(&temp_file_path);

            let output = cmd.output();
            let _ = fs::remove_file(&temp_file_path);

            let output = output.map_err(|e| e.to_string())?;
            if !output.status.success() {
                let err_str = String::from_utf8_lossy(&output.stderr);
                return Err(format!("Print execution failed: {}", err_str));
            }
            Ok(())
        }

        #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
        {
            let _ = (data, printer_name, opts);
            Err("Unsupported operating system for printing".to_string())
        }
    })
    .await
    .map_err(|e| format!("Print task join error: {e}"))?
}

/// Port used by the loopback asset server in production builds.
///
/// Production builds normally serve the frontend through the `tauri://localhost`
/// custom protocol. WKWebView does not treat custom schemes as a secure context, so
/// `Cross-Origin-Opener-Policy` / `Cross-Origin-Embedder-Policy` are ignored and
/// `SharedArrayBuffer` stays unavailable — which is exactly what LibreOffice WASM
/// (Emscripten pthreads) needs for the Office -> PDF tools. Serving the same assets
/// over `http://127.0.0.1:<port>` gives the page a trustworthy origin, so the
/// isolation headers actually take effect.
const DEFAULT_LOCALHOST_PORT: u16 = 9527;

/// Checks if a TCP port on 127.0.0.1 is available for binding.
fn is_port_available(port: u16) -> bool {
    std::net::TcpListener::bind(("127.0.0.1", port)).is_ok()
}

/// Finds the next available loopback port on 127.0.0.1.
/// If `preferred_port` is available, returns it.
/// If `preferred_port` is in use, sequentially tries the next free port (port + 1, port + 2, ...).
fn find_available_port(preferred_port: u16) -> u16 {
    for offset in 0..1000 {
        let candidate = preferred_port.saturating_add(offset);
        if is_port_available(candidate) {
            if candidate != preferred_port {
                eprintln!(
                    "pdfcraft: port {preferred_port} is in use, using next available port {candidate}"
                );
            }
            return candidate;
        }
    }

    preferred_port
}

/// Waits until the loopback asset server accepts connections.
///
/// The localhost plugin binds its port on a background thread, while the window is created
/// on the main thread. Loading the loopback URL before the bind completes makes the webview
/// land on a connection error that it never recovers from, so we wait for the port first.
fn wait_for_loopback(port: u16, timeout: std::time::Duration) -> bool {
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let deadline = std::time::Instant::now() + timeout;
    while std::time::Instant::now() < deadline {
        if std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(200)).is_ok()
        {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    false
}

fn main() {
    let cli_args: Vec<String> = env::args().collect();
    let initial_files = if cli_args.len() > 1 {
        extract_valid_file_paths(&cli_args[1..], None)
    } else {
        Vec::new()
    };
    let initial_files_state = CliFilesState(Mutex::new(initial_files));
    #[cfg(target_os = "linux")]
    {
        // Mitigate WebKitGTK / Mesa EGL display initialization failure under modern Wayland (EGL_BAD_PARAMETER)
        if env::var("WEBKIT_DISABLE_DMABUF_RENDERER").is_err() {
            #[allow(unused_unsafe)]
            unsafe {
                env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        if let Ok(exe_path) = env::current_exe() {
            if let Some(exe_dir) = exe_path.parent() {
                let data_dir = exe_dir.join("data");
                let portable_marker = exe_dir.join("portable.txt");
                let is_portable = exe_path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_lowercase().contains("portable"))
                    .unwrap_or(false)
                    || data_dir.exists()
                    || portable_marker.exists();

                if is_portable {
                    let _ = fs::create_dir_all(&data_dir);
                    #[allow(unused_unsafe)]
                    unsafe {
                        env::set_var("WEBVIEW2_USER_DATA_FOLDER", &data_dir);
                    }
                }
            }
        }
    }

    let use_loopback = !cfg!(dev);
    let preferred_port: u16 = env::var("PDFCRAFT_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(DEFAULT_LOCALHOST_PORT);
    let localhost_port = find_available_port(preferred_port);

    let mut context = tauri::generate_context!();

    // `dev` is enabled for `tauri dev` (no `custom-protocol` feature) and disabled for
    // production builds, so development keeps loading the Next.js dev server on
    // http://localhost:3000 with HMR intact.
    if use_loopback {
        // The window is created in `setup` below instead, once the loopback server is
        // actually accepting connections (see `wait_for_loopback`).
        context.config_mut().app.windows[0].create = false;
    }

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, argv, cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
            if argv.len() > 1 {
                let files = extract_valid_file_paths(&argv[1..], Some(Path::new(&cwd)));
                if !files.is_empty() {
                    if let Some(state) = app.try_state::<CliFilesState>() {
                        if let Ok(mut stored) = state.0.lock() {
                            stored.extend(files.clone());
                        }
                    }
                    if let Some(window) = app.get_webview_window("main") {
                        let _ = window.emit("open-files", files.clone());
                    }
                    let _ = app.emit("open-files", files);
                }
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(
            tauri_plugin_localhost::Builder::new(localhost_port)
                .host("127.0.0.1")
                .on_request(|_request, response| {
                    // `app.security.headers` only applies to the custom protocol, so the
                    // cross-origin isolation headers have to be added on the loopback
                    // server as well.
                    response.add_header("Cross-Origin-Opener-Policy", "same-origin");
                    response.add_header("Cross-Origin-Embedder-Policy", "require-corp");
                    response.add_header("Cross-Origin-Resource-Policy", "cross-origin");
                })
                .build(),
        )
        .setup(move |app| {
            app.manage(initial_files_state);
            if use_loopback {
                if !wait_for_loopback(localhost_port, std::time::Duration::from_secs(5)) {
                    eprintln!(
                        "pdfcraft: loopback asset server did not come up on port {localhost_port}"
                    );
                }
                let mut window_config = app.config().app.windows[0].clone();
                window_config.create = false;
                window_config.url = tauri::WebviewUrl::External(
                    format!("http://127.0.0.1:{localhost_port}/")
                        .parse()
                        .expect("loopback url is valid"),
                );
                tauri::WebviewWindowBuilder::from_config(app, &window_config)?.build()?;
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            open_files,
            save_file,
            read_file,
            write_file,
            get_temp_dir,
            open_url,
            get_system_printers,
            print_pdf_file,
            close_app,
            get_cli_open_files
        ])
        .run(context)
        .expect("error while running tauri application");
}

#[tauri::command]
fn close_app(app: tauri::AppHandle) {
    app.exit(0);
}
