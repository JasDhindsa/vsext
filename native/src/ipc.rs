use crate::{
    model::{PullReview, Registration},
    AppEvent, AppSender,
};
use fs2::FileExt;
use rand::RngCore;
use serde::Deserialize;
use std::{
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, AtomicUsize, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

pub type Peer = Arc<Mutex<TcpStream>>;
const MAX_FRAME: u64 = 32 * 1024;
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
enum Message {
    Hello {
        version: u32,
        token: String,
    },
    Register {
        #[serde(flatten)]
        registration: Registration,
    },
    Unregister,
    Restart,
    List {
        #[serde(rename = "requestId")]
        request_id: u64,
    },
    Select {
        kind: String,
        id: String,
    },
    ClearHistory,
    PullSessionChanged,
    PullPage(crate::pull_panel::Page),
    PullCount {
        revision: u64,
        count: Option<u32>,
    },
    PullReview {
        review: PullReview,
    },
    CancelPullReview {
        id: String,
    },
    Show {
        #[serde(default)]
        search: bool,
    },
}
pub struct Server {
    _lock: File,
    endpoint: PathBuf,
}
impl Drop for Server {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.endpoint);
    }
}
fn private_file(path: &Path) -> std::io::Result<File> {
    if fs::symlink_metadata(path).is_ok_and(|m| !m.is_file()) {
        return Err(std::io::Error::other("Unsafe lock file"));
    }
    let mut options = OpenOptions::new();
    options.create(true).truncate(false).read(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}
pub fn start(
    directory: &Path,
    proxy: AppSender,
) -> Result<Option<Server>, Box<dyn std::error::Error>> {
    if !directory.is_absolute() || fs::symlink_metadata(directory)?.file_type().is_symlink() {
        return Err("Unsafe runtime directory".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let stat = fs::metadata(directory)?;
        if stat.uid() != unsafe { libc::getuid() } || stat.mode() & 0o077 != 0 {
            return Err("Runtime directory must be owned by this user and mode 0700".into());
        }
    }
    let lock = private_file(&directory.join("companion.lock"))?;
    if lock.try_lock_exclusive().is_err() {
        return Ok(None);
    }
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))?;
    let secret = || {
        let mut random = [0; 32];
        rand::thread_rng().fill_bytes(&mut random);
        random
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    let token = secret();
    let proof = secret();
    let endpoint = directory.join("endpoint.json");
    // The exclusive lock makes stale endpoint replacement safe. Readers retry partial writes.
    let _ = fs::remove_file(&endpoint);
    let mut options = OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&endpoint)?;
    file.write_all(serde_json::to_string(&serde_json::json!({ "version": 1, "port": listener.local_addr()?.port(), "token": token, "proof":proof }))?.as_bytes())?;
    file.sync_all()?;
    let active = Arc::new(AtomicUsize::new(0));
    thread::spawn(move || {
        let next = AtomicU64::new(1);
        for stream in listener.incoming().flatten() {
            if active.fetch_add(1, Ordering::SeqCst) >= 64 {
                active.fetch_sub(1, Ordering::SeqCst);
                continue;
            }
            let proxy = proxy.clone();
            let token = token.clone();
            let proof = proof.clone();
            let active = active.clone();
            let connection = next.fetch_add(1, Ordering::SeqCst);
            thread::spawn(move || {
                if let Err(error) = serve(stream, &token, &proof, connection, &proxy) {
                    eprintln!(
                        "{{\"level\":\"debug\",\"event\":\"ipc_disconnect\",\"error\":{}}}",
                        serde_json::to_string(&error.to_string()).unwrap_or_default()
                    );
                }

                active.fetch_sub(1, Ordering::SeqCst);
            });
        }
    });
    Ok(Some(Server {
        _lock: lock,
        endpoint,
    }))
}
fn read_message(
    reader: &mut BufReader<TcpStream>,
    timeout: Duration,
) -> Result<Option<Message>, Box<dyn std::error::Error>> {
    let mut frame = Vec::new();
    // Enforce a total frame deadline even if bytes arrive a few at a time.
    let deadline = Instant::now() + timeout;
    loop {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .ok_or("Frame timed out")?;
        reader.get_ref().set_read_timeout(Some(remaining))?;
        let bytes = reader.fill_buf()?;
        if bytes.is_empty() {
            return if frame.is_empty() {
                Ok(None)
            } else {
                Err("Incomplete frame".into())
            };
        }
        let newline = bytes.iter().position(|&c| c == b'\n');
        let len = newline.map_or(bytes.len(), |i| i + 1);
        if frame.len() + len > MAX_FRAME as usize {
            return Err("Invalid frame length".into());
        }
        frame.extend_from_slice(&bytes[..len]);
        reader.consume(len);
        if newline.is_some() {
            break;
        }
    }
    Ok(Some(serde_json::from_slice(&frame)?))
}
fn token_matches(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.bytes()
        .zip(b.bytes())
        .fold(0u8, |result, (a, b)| result | (a ^ b))
        == 0
}
fn serve(
    stream: TcpStream,
    token: &str,
    proof: &str,
    connection: u64,
    proxy: &AppSender,
) -> Result<(), Box<dyn std::error::Error>> {
    stream.set_write_timeout(Some(Duration::from_millis(300)))?;
    let peer = Arc::new(Mutex::new(stream.try_clone()?));
    let mut reader = BufReader::new(stream);
    match read_message(&mut reader, Duration::from_secs(5))? {
        Some(Message::Hello {
            version: 1,
            token: received,
        }) if token_matches(&received, token) => {}
        _ => return Err("Authentication failed".into()),
    }
    // Only authenticated clients can wake the UI on disconnect.
    struct Connection<'a>(&'a AppSender, u64);
    impl Drop for Connection<'_> {
        fn drop(&mut self) {
            let _ = self.0.send_event(AppEvent::Disconnected(self.1));
        }
    }
    let _connection = Connection(proxy, connection);
    writeln!(
        peer.lock().map_err(|_| "Peer lock poisoned")?,
        "{}",
        serde_json::json!({"type":"ready","proof":proof,"features":["repositories","popover"],"version":env!("CARGO_PKG_VERSION")})
    )?;
    while let Some(message) = read_message(&mut reader, Duration::from_secs(45))? {
        match message {
            Message::Register { registration } if registration.valid() => {
                proxy.send_event(AppEvent::Register(connection, registration, peer.clone()))?;
            }
            Message::Unregister => break,
            Message::Restart => {
                proxy.send_event(AppEvent::Restart)?;
                break;
            }
            Message::List { request_id } => {
                proxy.send_event(AppEvent::List(request_id, peer.clone()))?;
            }
            Message::Select { kind, id }
                if (id.len() <= 8192 && (kind == "open" || kind == "recent"))
                    || (matches!(kind.as_str(), "refreshPullRequests" | "pullRequests")
                        && id.is_empty()) =>
            {
                proxy.send_event(AppEvent::Select(kind, id, peer.clone()))?;
            }
            Message::ClearHistory => {
                proxy.send_event(AppEvent::ClearHistory)?;
            }
            Message::PullSessionChanged => {
                proxy.send_event(AppEvent::PullSessionChanged(connection))?;
            }
            Message::PullPage(page) => {
                proxy.send_event(AppEvent::PullPage(connection, page))?;
            }
            Message::PullCount { revision, count } => {
                proxy.send_event(AppEvent::PullCount(connection, revision, count))?;
            }
            Message::PullReview { review } if review.valid() => {
                proxy.send_event(AppEvent::PullReview(connection, review))?;
            }
            Message::CancelPullReview { id } if id.len() <= 128 => {
                proxy.send_event(AppEvent::CancelPullReview(connection, id))?;
            }
            Message::Show { search } => {
                proxy.send_event(AppEvent::Show(None, search))?;
            }
            _ => return Err("Invalid message".into()),
        }
    }
    Ok(())
}
pub fn action(peer: &Peer, action: &str) {
    send(
        peer,
        &serde_json::json!({"type": "action", "action": action}),
    );
}
pub fn send(peer: &Peer, message: &serde_json::Value) {
    if let Ok(mut peer) = peer.lock() {
        if let Ok(frame) = serde_json::to_string(message) {
            if frame.len() <= 1024 * 1024 {
                let _ = writeln!(peer, "{frame}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn protocol_rejects_unknown_commands_and_wrong_tokens() {
        assert!(serde_json::from_str::<Message>(r#"{"type":"execute","command":"bad"}"#).is_err());
        assert!(token_matches("abc", "abc"));
        assert!(!token_matches("abc", "abd"));
        assert!(!token_matches("abc", "ab"));
    }
    #[test]
    fn registration_wire_format_is_shared_with_extension() {
        let message: Message = serde_json::from_str(r#"{"type":"register","id":"test","name":"repo","detail":"/repo","branch":"main","focused":true,"observedAt":100}"#).unwrap();
        assert!(matches!(message, Message::Register { registration } if registration.valid()));
    }
}
