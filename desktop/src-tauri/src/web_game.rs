//! Serve a browser game from the open project on loopback, for the Play view and the
//! user's browser. Standard library only. The game gets its own origin, so it cannot
//! reach the app, and its policy keeps it off other local services such as Studio.
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

const MANIFEST: &str = "age.game.json";
/// Build view's script. The leading dot keeps the name clear of any file a game can serve.
const BRIDGE_PATH: &str = ".age/bridge.js";
const BRIDGE: &str = include_str!("../../src/age/gameBridge.js");
/// AGE's own frame asks for the page with this query. Browsers get the page as written.
const FRAMED: &str = "age";
const MAX_HEAD: u64 = 16 * 1024;
const MAX_FILES: usize = 20_000;
const HEADERS: &str = "Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n\
    Referrer-Policy: no-referrer\r\nConnection: close\r\n";
const CSP: &str = "default-src 'self' https: data: blob:; \
    script-src 'self' https: blob: 'unsafe-inline' 'unsafe-eval'; \
    style-src 'self' https: 'unsafe-inline'; connect-src 'self' https: wss: data: blob:; \
    worker-src 'self' blob:; frame-src 'none'; object-src 'none'; form-action 'none'";

#[derive(Debug)]
struct Game {
    name: String,
    folder: PathBuf,
    entry: String,
}

#[derive(serde::Serialize)]
pub struct WebGame {
    name: String,
    url: String,
}

fn plain(relative: &Path) -> bool {
    let mut parts = relative.components().peekable();
    parts.peek().is_some()
        && parts.all(|part| {
            matches!(part, Component::Normal(name) if !name.to_string_lossy().starts_with('.'))
        })
}

/// A file inside `root` that is neither hidden nor reached through an outside link.
fn inside(root: &Path, relative: &Path) -> Option<PathBuf> {
    if !plain(relative) {
        return None;
    }
    let path = root.join(relative).canonicalize().ok()?;
    let real = path.strip_prefix(root).ok()?;
    (plain(real) && path.is_file()).then_some(path)
}

fn game(cwd: &str, manifest: &str) -> Result<Game, String> {
    let root = crate::fs::expand_home(cwd)
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let file = inside(&root, Path::new(manifest))
        .ok_or("Choose a browser game inside the current folder.")?;
    let folder = file.parent().ok_or("Missing game folder")?.to_path_buf();
    let fallback = folder
        .file_name()
        .map_or("Game".into(), |n| n.to_string_lossy().into_owned());
    let file_name = file.file_name().unwrap_or_default().to_string_lossy();
    if file_name != MANIFEST {
        if !file_name.ends_with(".html") {
            return Err("Select a browser game.".into());
        }
        let entry = file_name.into_owned();
        return Ok(Game {
            name: fallback,
            folder,
            entry,
        });
    }
    let text = std::fs::read_to_string(&file).map_err(|e| e.to_string())?;
    let json: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("{MANIFEST} is not valid JSON: {e}"))?;
    let entry = json["entry"].as_str().unwrap_or("index.html").to_owned();
    if !entry.ends_with(".html") || inside(&folder, Path::new(&entry)).is_none() {
        return Err(format!("{MANIFEST} needs an \"entry\" HTML file."));
    }
    let name = json["name"]
        .as_str()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map_or(fallback, |name| name.chars().take(80).collect());
    Ok(Game {
        name,
        folder,
        entry,
    })
}

type Roots = Arc<Mutex<HashMap<String, PathBuf>>>;
struct Server {
    port: u16,
    roots: Roots,
}

fn start() -> Result<Server, String> {
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let roots = Roots::default();
    let shared = roots.clone();
    std::thread::Builder::new()
        .name("web-game".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                let roots = shared.clone();
                std::thread::spawn(move || {
                    let _ = serve(stream, port, &roots);
                });
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(Server { port, roots })
}

/// The address of a folder. The random token keeps other pages from guessing it.
fn publish(folder: &Path, entry: &str) -> Result<String, String> {
    static SERVER: OnceLock<Mutex<Option<Server>>> = OnceLock::new();
    let mut slot = SERVER
        .get_or_init(Default::default)
        .lock()
        .map_err(|e| e.to_string())?;
    if slot.is_none() {
        *slot = Some(start()?);
    }
    let server = slot.as_ref().ok_or("Game server unavailable")?;
    let mut roots = server.roots.lock().map_err(|e| e.to_string())?;
    let token = match roots.iter().find(|(_, root)| *root == folder) {
        Some((token, _)) => token.clone(),
        None => {
            let token = uuid::Uuid::new_v4().simple().to_string();
            roots.insert(token.clone(), folder.to_path_buf());
            token
        }
    };
    let path: Vec<_> = entry.split('/').map(encode).collect();
    Ok(format!(
        "http://127.0.0.1:{}/{token}/{}",
        server.port,
        path.join("/")
    ))
}

fn encode(part: &str) -> String {
    part.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn decode(part: &str) -> Option<String> {
    let mut out = Vec::new();
    let mut bytes = part.bytes();
    while let Some(b) = bytes.next() {
        if b == b'%' {
            let hex = [bytes.next()?, bytes.next()?];
            out.push(u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?);
        } else {
            out.push(b);
        }
    }
    String::from_utf8(out).ok()
}

fn mime(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase());
    match ext.as_deref().unwrap_or_default() {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "gltf" | "map" => "application/json",
        "wasm" => "application/wasm",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "gif" => "image/gif",
        "ico" => "image/x-icon",
        "mp3" => "audio/mpeg",
        "ogg" => "audio/ogg",
        "wav" => "audio/wav",
        "m4a" => "audio/mp4",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "glb" => "model/gltf-binary",
        "txt" | "md" | "glsl" | "vert" | "frag" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// `bytes=a-b`, `bytes=a-` or `bytes=-n`. Media elements in WebKit require ranges.
fn range(value: &str, len: u64) -> Option<(u64, u64)> {
    let (from, to) = value.trim().strip_prefix("bytes=")?.split_once('-')?;
    let last = len.checked_sub(1)?;
    let (from, to) = match (from, to) {
        ("", n) => (len.saturating_sub(n.parse().ok()?), last),
        (a, "") => (a.parse().ok()?, last),
        (a, b) => (a.parse().ok()?, b.parse::<u64>().ok()?.min(last)),
    };
    (from <= to).then_some((from, to))
}

fn serve(mut stream: TcpStream, port: u16, roots: &Roots) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    stream.set_write_timeout(Some(Duration::from_secs(30)))?;
    let mut lines = BufReader::new((&stream).take(MAX_HEAD)).lines();
    let first = lines.next().transpose()?.unwrap_or_default();
    let (mut host, mut wanted) = (String::new(), None);
    for line in lines {
        let line = line?;
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("host") {
                host = value.trim().to_owned();
            } else if name.eq_ignore_ascii_case("range") {
                wanted = Some(value.to_owned());
            }
        }
    }
    let mut request = first.split(' ');
    let method = request.next().unwrap_or_default();
    let target = request.next().unwrap_or_default();
    // A fixed host stops other sites from reaching this server through DNS tricks.
    let found = (host == format!("127.0.0.1:{port}") && matches!(method, "GET" | "HEAD"))
        .then(|| locate(target, roots))
        .flatten();
    let Some((path, framed)) = found else {
        return stream.write_all(
            b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
    };
    let extra = match &path {
        Found::Bridge => Some(BRIDGE.as_bytes().to_vec()),
        Found::File(path) if framed && mime(path).starts_with("text/html") => {
            let mut page = std::fs::read(path)?;
            page.extend_from_slice(b"\n<script type=\"module\" src=\"");
            page.extend_from_slice(bridge_url(target).as_bytes());
            page.extend_from_slice(b"\"></script>\n");
            Some(page)
        }
        Found::File(_) => None,
    };
    if let Some(body) = extra {
        let kind = if matches!(path, Found::Bridge) {
            "text/javascript; charset=utf-8"
        } else {
            "text/html; charset=utf-8"
        };
        let head = format!("HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n{HEADERS}Content-Security-Policy: {CSP}\r\n\r\n", body.len());
        stream.write_all(head.as_bytes())?;
        if method == "GET" {
            stream.write_all(&body)?;
        }
        return stream.flush();
    }
    let Found::File(path) = path else {
        return Ok(());
    };
    let mut file = std::fs::File::open(&path)?;
    let len = file.metadata()?.len();
    let part = wanted.as_deref().and_then(|value| range(value, len));
    let (from, count) = part.map_or((0, len), |(a, b)| (a, b - a + 1));
    let mut head =
        format!(
        "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {count}\r\nAccept-Ranges: bytes\r\n\
         {HEADERS}Content-Security-Policy: {CSP}\r\n",
        if part.is_some() { "206 Partial Content" } else { "200 OK" },
        mime(&path),
    );
    if let Some((a, b)) = part {
        head += &format!("Content-Range: bytes {a}-{b}/{len}\r\n");
    }
    stream.write_all((head + "\r\n").as_bytes())?;
    if method == "GET" {
        file.seek(SeekFrom::Start(from))?;
        std::io::copy(&mut file.take(count), &mut stream)?;
    }
    stream.flush()
}

enum Found {
    Bridge,
    File(PathBuf),
}

/// What to send, and whether AGE's own frame asked for it.
fn locate(target: &str, roots: &Roots) -> Option<(Found, bool)> {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let (token, rest) = path.strip_prefix('/')?.split_once('/')?;
    let root = roots.lock().ok()?.get(token)?.clone();
    if rest == BRIDGE_PATH {
        return Some((Found::Bridge, false));
    }
    let file = inside(&root, Path::new(&decode(rest)?))?;
    Some((Found::File(file), query == FRAMED))
}

/// `/token/.age/bridge.js` for any page of that game, however deep.
fn bridge_url(target: &str) -> String {
    let token = target.split('/').nth(1).unwrap_or_default();
    format!("/{token}/{BRIDGE_PATH}")
}

/// Changes whenever a game file is added, removed or saved.
fn revision(folder: &Path) -> String {
    let mut hash = DefaultHasher::new();
    let (mut folders, mut seen) = (vec![folder.to_path_buf()], 0);
    while let Some(dir) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let name = entry.file_name();
            let text = name.to_string_lossy();
            if text.starts_with('.') || text == "node_modules" {
                continue;
            }
            // Does not follow links, so a link cycle cannot trap the scan.
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                folders.push(entry.path());
                continue;
            }
            seen += 1;
            if seen > MAX_FILES {
                return format!("{:x}", hash.finish());
            }
            (entry.path(), meta.len(), meta.modified().ok()).hash(&mut hash);
        }
    }
    format!("{:x}", hash.finish())
}

async fn blocking<T: Send + 'static>(
    window: tauri::WebviewWindow,
    run: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    if window.label() != "main" {
        return Err("Use the main AGE window.".into());
    }
    tauri::async_runtime::spawn_blocking(run)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn web_game_open(
    window: tauri::WebviewWindow,
    cwd: String,
    manifest: String,
) -> Result<WebGame, String> {
    blocking(window, move || {
        let game = game(&cwd, &manifest)?;
        let url = publish(&game.folder, &game.entry)?;
        Ok(WebGame {
            name: game.name,
            url,
        })
    })
    .await
}

#[tauri::command]
pub async fn web_game_revision(
    window: tauri::WebviewWindow,
    cwd: String,
    manifest: String,
) -> Result<String, String> {
    blocking(window, move || Ok(revision(&game(&cwd, &manifest)?.folder))).await
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn project() -> Temp {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        for (path, text) in [
            (
                "my game/age.game.json",
                r#"{"name":" Dawn ","entry":"index.html"}"#,
            ),
            ("my game/index.html", "<p>hello</p>"),
            ("my game/src/main.js", "0123456789"),
            ("my game/.env", "SECRET"),
            ("my game/.git/config", "SECRET"),
            ("secret.txt", "SECRET"),
        ] {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        Temp(root.canonicalize().unwrap())
    }
    fn request(url: &str, path: &str, extra: &str, host: Option<&str>) -> String {
        let address = url
            .strip_prefix("http://")
            .unwrap()
            .split('/')
            .next()
            .unwrap();
        let mut stream = TcpStream::connect(address).unwrap();
        let host = host.unwrap_or(address);
        write!(stream, "GET {path} HTTP/1.1\r\nHost: {host}\r\n{extra}\r\n").unwrap();
        let mut out = String::new();
        stream.read_to_string(&mut out).unwrap();
        out
    }

    #[test]
    fn serves_only_the_games_own_visible_files() {
        let temp = project();
        let found = game(temp.0.to_str().unwrap(), "my game/age.game.json").unwrap();
        assert_eq!(found.name, "Dawn");
        let url = publish(&found.folder, &found.entry).unwrap();
        assert_eq!(url, publish(&found.folder, &found.entry).unwrap());
        let base = url[url.find("1:").unwrap()..].split_once('/').unwrap().1;
        let base = format!("/{}", base.strip_suffix("index.html").unwrap());
        let get = |path: &str| request(&url, &format!("{base}{path}"), "", None);

        let page = get("index.html?v=2");
        assert!(page.starts_with("HTTP/1.1 200") && page.ends_with("<p>hello</p>"));
        assert!(page.contains("Content-Security-Policy: default-src 'self'"));
        assert!(get("src/main.js").contains("text/javascript"));
        let framed = get("index.html?age");
        let token = base.trim_matches('/');
        assert!(framed.contains("<p>hello</p>"));
        assert!(framed.contains(&format!("src=\"/{token}/.age/bridge.js\"")));
        assert!(!page.contains("bridge.js") && !get("src/main.js?age").contains("bridge.js"));
        assert!(get(".age/bridge.js").ends_with(BRIDGE));
        assert!(get(".age/other.js").starts_with("HTTP/1.1 404"));
        let part = request(
            &url,
            &format!("{base}src/main.js"),
            "Range: bytes=2-4\r\n",
            None,
        );
        assert!(part.starts_with("HTTP/1.1 206") && part.ends_with("\r\n\r\n234"));
        assert!(part.contains("Content-Range: bytes 2-4/10"));

        for path in [
            ".env",
            ".git/config",
            "%2eenv",
            "../secret.txt",
            "%2e%2e/secret.txt",
            "..%2fsecret.txt",
            "src",
            "",
        ] {
            let reply = get(path);
            assert!(reply.starts_with("HTTP/1.1 404"), "{path}: {reply}");
        }
        assert!(request(&url, "/wrong/index.html", "", None).starts_with("HTTP/1.1 404"));
        let page = format!("{base}index.html");
        assert!(request(&url, &page, "", Some("evil.example")).starts_with("HTTP/1.1 404"));
        #[cfg(unix)]
        {
            let link = temp.0.join("my game/link.txt");
            std::os::unix::fs::symlink(temp.0.join("secret.txt"), link).unwrap();
            assert!(get("link.txt").starts_with("HTTP/1.1 404"));
        }
    }

    #[test]
    fn rejects_manifests_that_point_elsewhere() {
        let temp = project();
        let cwd = temp.0.to_str().unwrap();
        for entry in [
            "../secret.html",
            "/etc/passwd",
            "missing.html",
            "src/main.js",
        ] {
            let text = serde_json::json!({ "entry": entry }).to_string();
            std::fs::write(temp.0.join("my game/age.game.json"), text).unwrap();
            assert!(game(cwd, "my game/age.game.json").is_err(), "{entry}");
        }
        assert!(game(cwd, "secret.txt").is_err());
        assert_eq!(game(cwd, "my game/index.html").unwrap().name, "my game");
    }

    #[test]
    fn revision_follows_visible_files() {
        let temp = project();
        let folder = temp.0.join("my game");
        let first = revision(&folder);
        assert_eq!(first, revision(&folder));
        std::fs::write(folder.join(".git/config"), "changed!").unwrap();
        assert_eq!(first, revision(&folder));
        std::fs::write(folder.join("src/main.js"), "changed").unwrap();
        assert_ne!(first, revision(&folder));
    }

    #[test]
    fn reads_byte_ranges() {
        assert_eq!(range("bytes=0-", 10), Some((0, 9)));
        assert_eq!(range("bytes=-3", 10), Some((7, 9)));
        assert_eq!(range("bytes=4-99", 10), Some((4, 9)));
        assert_eq!(range("bytes=12-", 10), None);
        assert_eq!(range("bytes=0-", 0), None);
    }
}
