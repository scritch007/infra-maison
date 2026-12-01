use axum::{
    extract::{ConnectInfo, DefaultBodyLimit, Query, State},
    http::{header, HeaderValue, Request, StatusCode},
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
    routing::get,
    Json, Router,
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::Command,
    sync::Mutex,
};

const BIND: &str = "192.168.100.36:8094";
const DMZ_PROXY: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 168, 30, 10));
const INTERNAL_PROXY: IpAddr = IpAddr::V4(Ipv4Addr::new(172, 30, 100, 10));
const SYNC_HOST: &str = "sync.skritchz.fr";
const SYNC_ORIGIN: &str = "https://sync.skritchz.fr";
const SOURCE: &str = "/mnt/alldebrid";
const DESTINATION: &str = "/mnt/raid1/samba/telechargements";
// The FUSE mount truncates reads of files AllDebrid lists as 0 bytes, so copies
// read from the rclone remote behind the mount; the mount is only used to browse.
const REMOTE: &str = "alldebrid:";
const RCLONE_CONFIG: &str = "/etc/rclone-alldebrid/rclone.conf";

const RECENT_ERRORS: usize = 5;

type SharedJob = Arc<Mutex<Option<Job>>>;

#[derive(Clone)]
struct App {
    job: SharedJob,
}

#[derive(Clone, Serialize)]
struct Job {
    folder: String,
    status: String,
    message: String,
    progress: Option<Progress>,
}

/// Mirrors the `stats` object of rclone's JSON log; unknown fields are ignored.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Progress {
    bytes: u64,
    speed: f64,
    elapsed_time: f64,
    errors: u64,
    checks: u64,
    transfers: u64,
    total_transfers: u64,
    transferring: Vec<Transfer>,
    #[serde(skip_deserializing)]
    recent_errors: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Transfer {
    name: String,
    bytes: u64,
    size: u64,
}

#[derive(Deserialize)]
struct LogLine {
    #[serde(default)]
    level: String,
    #[serde(default)]
    msg: String,
    #[serde(default)]
    object: String,
    stats: Option<Progress>,
}

/// Updates `progress` from one rclone JSON log line and returns the text to log, if any.
fn apply_log_line(line: &str, progress: &mut Progress) -> Option<String> {
    let line = line.trim();
    if line.is_empty() {
        return None;
    }
    let Ok(entry) = serde_json::from_str::<LogLine>(line) else {
        return Some(line.to_string());
    };
    if let Some(stats) = entry.stats {
        let recent_errors = std::mem::take(&mut progress.recent_errors);
        *progress = Progress {
            recent_errors,
            ..stats
        };
        return None;
    }
    let text = if entry.object.is_empty() {
        entry.msg
    } else {
        format!("{}: {}", entry.object, entry.msg)
    };
    if entry.level == "error" {
        if progress.recent_errors.len() == RECENT_ERRORS {
            progress.recent_errors.remove(0);
        }
        progress.recent_errors.push(text.clone());
    }
    Some(format!("{}: {text}", entry.level))
}

#[derive(Deserialize)]
struct Folder {
    #[serde(default)]
    path: String,
}

#[derive(Serialize)]
struct Listing {
    path: String,
    folders: Vec<String>,
}

#[derive(Serialize)]
struct ErrorBody {
    error: String,
}

struct AppError(StatusCode, String);

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        (self.0, Json(ErrorBody { error: self.1 })).into_response()
    }
}

fn internal(message: impl Into<String>) -> AppError {
    let message = message.into();
    eprintln!("{message}");
    AppError(StatusCode::INTERNAL_SERVER_ERROR, message)
}

fn relative_folder(value: &str) -> Result<PathBuf, String> {
    if value.is_empty()
        || value.len() > 2048
        || value.contains(['\\', ':', '\0'])
        || value.chars().any(char::is_control)
        || value
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return Err("Select a folder below the AllDebrid root.".into());
    }
    Ok(PathBuf::from(value))
}

fn directory_below(root: &Path, relative: &Path) -> Result<PathBuf, String> {
    let mut path = root.to_path_buf();
    for part in relative {
        path.push(part);
        let metadata =
            fs::symlink_metadata(&path).map_err(|e| format!("Cannot open folder: {e}"))?;
        if !metadata.is_dir() || metadata.is_symlink() {
            return Err("Only real directories can be selected; symlinks are not allowed.".into());
        }
    }
    Ok(path)
}

fn reject_destination_symlinks(path: &Path) -> Result<(), String> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("Cannot inspect destination: {e}")),
    };
    if metadata.is_symlink() {
        return Err("Destination contains a symlink; copy refused.".into());
    }
    if metadata.is_dir() {
        for entry in fs::read_dir(path).map_err(|e| format!("Cannot read destination: {e}"))? {
            reject_destination_symlinks(
                &entry
                    .map_err(|e| format!("Cannot inspect destination entry: {e}"))?
                    .path(),
            )?;
        }
    }
    Ok(())
}

fn prepare_copy(
    source: &Path,
    destination: &Path,
    folder: &str,
) -> Result<(PathBuf, PathBuf), String> {
    let relative = relative_folder(folder)?;
    let source = directory_below(source, &relative)?;
    let mut target = destination.to_path_buf();
    for part in &relative {
        target.push(part);
        match fs::symlink_metadata(&target) {
            Ok(metadata) if !metadata.is_dir() || metadata.is_symlink() => {
                return Err("Destination path is not a real directory.".into());
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("Cannot inspect destination: {e}")),
        }
    }
    reject_destination_symlinks(&target)?;
    Ok((source, target))
}

async fn require_mount() -> Result<(), String> {
    let mounts = fs::read_to_string("/proc/self/mountinfo")
        .map_err(|e| format!("Cannot check AllDebrid mount: {e}"))?;
    let mounted = mounts.lines().any(|line| {
        let Some((mount, filesystem)) = line.split_once(" - ") else {
            return false;
        };
        mount.split_whitespace().nth(4) == Some(SOURCE)
            && filesystem.split_whitespace().next() == Some("fuse.rclone")
    });
    if !mounted {
        return Err("AllDebrid is not mounted. Start alldebrid-webdav.service first.".into());
    }
    Ok(())
}

async fn copy_folder(
    source: String,
    target: PathBuf,
    config: &str,
    job: SharedJob,
) -> Result<(), String> {
    let mut child = Command::new("/usr/bin/rclone")
        .args(["--config", config, "copy"])
        .arg(source)
        .arg(target)
        .args([
            "--ignore-existing",
            // AllDebrid reports some files as 0 bytes although they read fully.
            "--ignore-size",
            "--retries",
            "1",
            "--low-level-retries",
            "3",
            "--transfers",
            "2",
            "--checkers",
            "4",
            "--stats",
            "2s",
            "--stats-log-level",
            "NOTICE",
            "--log-level",
            "NOTICE",
            "--use-json-log",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("Cannot start rclone: {e}"))?;
    let stderr = child.stderr.take().ok_or("Cannot capture rclone output.")?;
    let mut reader = BufReader::new(stderr);
    let mut line = Vec::new();
    let mut progress = Progress::default();
    loop {
        line.clear();
        let size = reader
            .read_until(b'\n', &mut line)
            .await
            .map_err(|e| format!("Cannot read rclone output: {e}"))?;
        if size == 0 {
            break;
        }
        if let Some(text) = apply_log_line(&String::from_utf8_lossy(&line), &mut progress) {
            eprintln!("rclone {text}");
        }
        if let Some(current) = job.lock().await.as_mut() {
            current.progress = Some(progress.clone());
        }
    }
    let status = child
        .wait()
        .await
        .map_err(|e| format!("Cannot wait for rclone: {e}"))?;
    if !status.success() {
        return Err(format!(
            "Copy failed ({status}) with {} file error(s). Run the copy again to retry missing files.",
            progress.errors
        ));
    }
    Ok(())
}

async fn folders(Query(query): Query<Folder>) -> Result<Json<Listing>, AppError> {
    require_mount().await.map_err(internal)?;
    let listing = tokio::task::spawn_blocking(move || {
        let relative = if query.path.is_empty() {
            PathBuf::new()
        } else {
            relative_folder(&query.path)?
        };
        let path = directory_below(Path::new(SOURCE), &relative)?;
        let mut folders = Vec::new();
        for entry in fs::read_dir(path).map_err(|e| format!("Cannot list AllDebrid: {e}"))? {
            let entry = entry.map_err(|e| format!("Cannot read AllDebrid entry: {e}"))?;
            if entry
                .file_type()
                .map_err(|e| format!("Cannot inspect AllDebrid entry: {e}"))?
                .is_dir()
            {
                folders.push(
                    entry
                        .file_name()
                        .into_string()
                        .map_err(|_| "A folder name is not valid UTF-8.")?,
                );
            }
        }
        folders.sort();
        Ok::<_, String>(Listing {
            path: query.path,
            folders,
        })
    })
    .await
    .map_err(|e| internal(format!("Folder listing task failed: {e}")))?
    .map_err(internal)?;
    Ok(Json(listing))
}

async fn start_copy(
    State(app): State<App>,
    Json(folder): Json<Folder>,
) -> Result<StatusCode, AppError> {
    relative_folder(&folder.path).map_err(|e| AppError(StatusCode::BAD_REQUEST, e))?;
    require_mount().await.map_err(internal)?;
    let mut current = app.job.lock().await;
    if current.as_ref().is_some_and(|job| job.status == "running") {
        return Err(AppError(
            StatusCode::CONFLICT,
            "A copy is already running.".into(),
        ));
    }
    *current = Some(Job {
        folder: folder.path.clone(),
        status: "running".into(),
        message: "Copying; existing files are skipped.".into(),
        progress: None,
    });
    drop(current);
    tokio::spawn(async move {
        let path = folder.path.clone();
        let prepared = tokio::task::spawn_blocking(move || {
            prepare_copy(Path::new(SOURCE), Path::new(DESTINATION), &path)
        })
        .await;
        let result = match prepared {
            Ok(Ok((_, target))) => {
                copy_folder(
                    // Without the trailing slash, rclone's http backend treats the folder as a file.
                    format!("{REMOTE}{}/", folder.path),
                    target,
                    RCLONE_CONFIG,
                    app.job.clone(),
                )
                .await
            }
            Ok(Err(error)) => Err(error),
            Err(error) => Err(format!("Copy preparation task failed: {error}")),
        };
        let (status, message) = match result {
            Ok(()) => (
                "completed",
                "Copy completed. Existing files were preserved.".into(),
            ),
            Err(error) => {
                eprintln!("Copy job failed: {error}");
                ("failed", error)
            }
        };
        if let Some(job) = app.job.lock().await.as_mut() {
            job.status = status.into();
            job.message = message;
            if let Some(progress) = job.progress.as_mut() {
                progress.transferring.clear();
            }
        }
    });
    Ok(StatusCode::ACCEPTED)
}

async fn job(State(app): State<App>) -> Json<Option<Job>> {
    Json(app.job.lock().await.clone())
}

fn allowed_request(peer: IpAddr, host: &str, origin: Option<&str>, mutation: bool) -> bool {
    let direct = match peer {
        IpAddr::V4(ip) => ip.is_loopback() || ip.octets()[..3] == [192, 168, 100],
        IpAddr::V6(_) => false,
    } && host == BIND
        && (!mutation || origin == Some("http://192.168.100.36:8094"));
    let proxied = (peer == DMZ_PROXY || peer == INTERNAL_PROXY)
        && host == SYNC_HOST
        && (!mutation || origin == Some(SYNC_ORIGIN));
    direct || proxied
}

async fn protect(
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    request: Request<axum::body::Body>,
    next: Next,
) -> Response {
    let host = request
        .headers()
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let origin = request
        .headers()
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok());
    if !allowed_request(peer.ip(), host, origin, request.method() != "GET") {
        return (
            StatusCode::FORBIDDEN,
            "Only authorized LAN requests from this page are allowed.",
        )
            .into_response();
    }
    let mut response = next.run(request).await;
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response.headers_mut().insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    response.headers_mut().insert("content-security-policy", HeaderValue::from_static(
        "default-src 'self'; script-src 'self'; style-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'",
    ));
    response
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let app = Router::new()
        .route("/", get(|| async { Html(include_str!("index.html")) }))
        .route(
            "/app.js",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
                    include_str!("app.js"),
                )
            }),
        )
        .route(
            "/style.css",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
                    include_str!("style.css"),
                )
            }),
        )
        .route("/api/folders", get(folders))
        .route("/api/job", get(job).post(start_copy))
        .layer(DefaultBodyLimit::max(4096))
        .layer(middleware::from_fn(protect))
        .with_state(App {
            job: Arc::new(Mutex::new(None)),
        });
    let listener = tokio::net::TcpListener::bind(BIND).await?;
    eprintln!("Folder picker listening on http://{BIND}");
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_paths_that_escape_or_select_the_root() {
        for value in [
            "", "/", "../other", "a/../b", "/etc", "a//b", "a\\b", "a/.", "a\nb",
        ] {
            assert!(relative_folder(value).is_err(), "{value:?}");
        }
        assert_eq!(
            relative_folder("Series/Season 1").unwrap(),
            PathBuf::from("Series/Season 1")
        );
    }

    #[test]
    fn blocks_cross_origin_and_non_lan_requests() {
        let lan = "192.168.100.42".parse().unwrap();
        assert!(allowed_request(
            lan,
            BIND,
            Some("http://192.168.100.36:8094"),
            true
        ));
        assert!(!allowed_request(lan, BIND, None, true));
        assert!(!allowed_request(
            lan,
            BIND,
            Some("http://evil.example"),
            true
        ));
        assert!(!allowed_request(lan, "evil.example", None, false));
        assert!(!allowed_request(
            "192.168.30.10".parse().unwrap(),
            BIND,
            None,
            false
        ));
    }

    #[test]
    fn allows_sync_hostname_only_through_the_proxy() {
        let proxy = DMZ_PROXY;
        let internal_proxy = INTERNAL_PROXY;
        let other = "192.168.30.11".parse().unwrap();
        let lan = "192.168.100.42".parse().unwrap();
        assert!(allowed_request(proxy, SYNC_HOST, None, false));
        assert!(allowed_request(internal_proxy, SYNC_HOST, None, false));
        assert!(allowed_request(
            internal_proxy,
            SYNC_HOST,
            Some(SYNC_ORIGIN),
            true
        ));
        assert!(allowed_request(proxy, SYNC_HOST, Some(SYNC_ORIGIN), true));
        assert!(!allowed_request(proxy, SYNC_HOST, None, true));
        assert!(!allowed_request(
            proxy,
            SYNC_HOST,
            Some("https://evil.example"),
            true
        ));
        assert!(!allowed_request(
            proxy,
            "evil.example",
            Some(SYNC_ORIGIN),
            true
        ));
        assert!(!allowed_request(other, SYNC_HOST, Some(SYNC_ORIGIN), true));
        assert!(!allowed_request(lan, SYNC_HOST, Some(SYNC_ORIGIN), true));
    }

    #[cfg(unix)]
    #[test]
    fn rejects_source_and_destination_symlinks() {
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("source");
        let target = root.path().join("target");
        fs::create_dir_all(source.join("Series")).unwrap();
        fs::create_dir_all(target.join("Series")).unwrap();
        symlink("/tmp", source.join("escape")).unwrap();
        assert!(prepare_copy(&source, &target, "escape").is_err());
        symlink("/tmp", target.join("Series/escape")).unwrap();
        assert!(prepare_copy(&source, &target, "Series").is_err());
        fs::remove_file(target.join("Series/escape")).unwrap();
        fs::remove_dir(target.join("Series")).unwrap();
        symlink("/tmp", target.join("Series")).unwrap();
        assert!(prepare_copy(&source, &target, "Series/Season 1").is_err());
    }

    #[test]
    fn parses_rclone_stats_and_keeps_recent_errors() {
        let mut progress = Progress::default();
        for i in 0..7 {
            let line = format!(
                r#"{{"level":"error","msg":"corrupted on transfer","object":"f{i}.dll","source":"x"}}"#
            );
            assert!(apply_log_line(&line, &mut progress).is_some());
        }
        let stats = r#"{"level":"warning","msg":"...","stats":{"bytes":20972424,"checks":1,"elapsedTime":1.04,"errors":7,"eta":null,"speed":0,"totalBytes":30005000,"totalTransfers":2,"transferring":[{"bytes":21000192,"eta":null,"name":"a.bin","percentage":70,"size":30000000,"speed":2.1}],"transfers":1},"time":"t"}"#;
        assert!(apply_log_line(stats, &mut progress).is_none());
        assert_eq!(progress.bytes, 20972424);
        assert_eq!((progress.transfers, progress.total_transfers), (1, 2));
        assert_eq!((progress.checks, progress.errors), (1, 7));
        assert_eq!(progress.transferring[0].name, "a.bin");
        assert_eq!(progress.recent_errors.len(), RECENT_ERRORS);
        assert_eq!(progress.recent_errors[0], "f2.dll: corrupted on transfer");
        assert_eq!(
            apply_log_line("not json", &mut progress).as_deref(),
            Some("not json")
        );
    }

    #[tokio::test]
    async fn copies_only_selected_folder_and_preserves_existing_files() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("source");
        let target = root.path().join("target");
        fs::create_dir_all(source.join("Series/Season 1")).unwrap();
        fs::create_dir_all(source.join("Other")).unwrap();
        fs::create_dir_all(target.join("Series/Season 1")).unwrap();
        fs::write(source.join("Series/Season 1/new.txt"), "new").unwrap();
        fs::write(source.join("Series/Season 1/existing.txt"), "remote").unwrap();
        fs::write(source.join("Other/ignored.txt"), "not selected").unwrap();
        fs::write(target.join("Series/Season 1/existing.txt"), "local").unwrap();
        fs::write(target.join("Series/Season 1/local-only.txt"), "keep").unwrap();
        let (from, to) = prepare_copy(&source, &target, "Series/Season 1").unwrap();
        let job: SharedJob = Arc::new(Mutex::new(Some(Job {
            folder: "Series/Season 1".into(),
            status: "running".into(),
            message: String::new(),
            progress: None,
        })));
        copy_folder(
            from.to_string_lossy().into_owned(),
            to,
            "/dev/null",
            job.clone(),
        )
        .await
        .unwrap();
        let progress = job.lock().await.as_ref().unwrap().progress.clone().unwrap();
        assert_eq!((progress.transfers, progress.checks), (1, 1));
        assert_eq!(progress.bytes, 3);
        assert_eq!(
            fs::read_to_string(target.join("Series/Season 1/new.txt")).unwrap(),
            "new"
        );
        assert_eq!(
            fs::read_to_string(target.join("Series/Season 1/existing.txt")).unwrap(),
            "local"
        );
        assert!(target.join("Series/Season 1/local-only.txt").exists());
        assert!(!target.join("Other").exists());
    }
}
