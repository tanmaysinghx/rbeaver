//! SSH tunnels (DBeaver's SSH tab), over the pure-Rust `russh` client.
//!
//! A [`Tunnel`] listens on a free port of 127.0.0.1 and forwards every connection to the database through the SSH
//! server, like `ssh -L`. It lives on its own thread and closes when the last driver or cancel handle using it is
//! dropped. The server's key must be in `known_hosts`: an unknown key is reported as [`DriverError::HostKey`] so the
//! user can decide, a changed one is refused.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rbeaver_core::{ConnectionConfig, DriverError, HostKeyPrompt, SshAuth, SshConfig};
use russh::client::{self, AuthResult, KeyboardInteractiveAuthResponse};
use russh::keys::known_hosts::{known_host_keys_path, learn_known_hosts_path};
use russh::keys::{Algorithm, HashAlg, PrivateKeyWithHashAlg, PublicKey, PublicKeyOrCertificate};
use russh::{ChannelOpenFailure, Disconnect, MethodKind, MethodSet};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;
use tokio::task::JoinSet;

/// Reaching the server and signing in, together.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// How long open connections may take to finish once the tunnel is no longer used.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(1);

type LastError = Arc<Mutex<Option<String>>>;

pub(crate) struct Tunnel {
    addr: SocketAddr,
    server: String,
    /// Why the last forwarded connection failed; the driver itself only sees a closed socket.
    error: LastError,
    /// Dropping it ends the tunnel's thread.
    _stop: oneshot::Sender<()>,
}

struct Ready {
    addr: SocketAddr,
    server: String,
}

impl Tunnel {
    /// Sign in to the SSH server and start forwarding. Blocks until the tunnel can be used.
    pub(crate) fn open(cfg: &ConnectionConfig, known_hosts: &Path) -> Result<Self, DriverError> {
        let ssh = cfg.ssh.clone();
        if ssh.host.trim().is_empty() {
            return Err(fail("the SSH host isn't set"));
        }
        if ssh.user.trim().is_empty() {
            return Err(fail("the SSH user name isn't set"));
        }
        let db_host = if cfg.host.trim().is_empty() { "localhost" } else { cfg.host.trim() };
        let Some(db_port) = cfg.port.or(cfg.engine.default_port()) else { return Err(fail("the database port isn't set")) };
        let target = (db_host.to_string(), db_port);
        let known_hosts = known_hosts.to_path_buf();
        let error = LastError::default();
        let last_error = error.clone();
        let (stop, stopped) = oneshot::channel();
        let (ready, opened) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("ssh-tunnel".into())
            .spawn(move || {
                let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
                    Ok(r) => r,
                    Err(e) => {
                        let _ = ready.send(Err(fail(e)));
                        return;
                    }
                };
                runtime.block_on(async move {
                    let connected = tokio::time::timeout(CONNECT_TIMEOUT, establish(&ssh, known_hosts)).await;
                    let started = match connected {
                        Ok(Ok((session, server))) => listen().await.map(|(listener, addr)| (session, server, listener, addr)),
                        Ok(Err(e)) => Err(e),
                        Err(_) => Err(fail(format!("no answer from {}:{} within 20 seconds", ssh.host.trim(), ssh.port))),
                    };
                    match started {
                        Ok((session, server, listener, addr)) => {
                            if ready.send(Ok(Ready { addr, server })).is_ok() {
                                serve(session, listener, target, last_error, stopped).await;
                            }
                        }
                        Err(e) => {
                            let _ = ready.send(Err(e));
                        }
                    }
                });
            })
            .map_err(fail)?;
        let Ready { addr, server } = opened.recv().map_err(|_| fail("the tunnel stopped unexpectedly"))??;
        Ok(Self { addr, server, error, _stop: stop })
    }

    /// Where the driver connects instead of the database's own address.
    pub(crate) fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// The server's identification ("OpenSSH_9.6").
    pub(crate) fn server(&self) -> &str {
        &self.server
    }

    /// Prefer the tunnel's own reason over the driver's "connection closed".
    pub(crate) fn explain(&self, e: DriverError) -> DriverError {
        match self.error.lock().ok().and_then(|mut e| e.take()) {
            Some(why) => fail(why),
            None => e,
        }
    }
}

fn fail(e: impl std::fmt::Display) -> DriverError {
    DriverError::Connect(format!("SSH tunnel: {e}"))
}

pub(crate) fn known_hosts_file() -> Result<PathBuf, DriverError> {
    std::env::home_dir().map(|h| h.join(".ssh").join("known_hosts")).ok_or_else(|| fail("no home directory for known_hosts"))
}

/// Add a key the user confirmed to `known_hosts`.
pub(crate) fn trust(key: &HostKeyPrompt, known_hosts: &Path) -> Result<(), String> {
    let public = PublicKey::from_openssh(&key.key).map_err(|e| e.to_string())?;
    let known = known_host_keys_path(&key.host, key.port, known_hosts).map_err(|e| e.to_string())?;
    if known.iter().any(|(_, k)| k.key_data() == public.key_data()) {
        return Ok(()); // confirmed twice, e.g. by two connections to the same server
    }
    learn_known_hosts_path(&key.host, key.port, &public, known_hosts).map_err(|e| format!("can't write {}: {e}", known_hosts.display()))
}

struct Client {
    host: String,
    port: u16,
    known: Vec<PublicKey>,
    known_hosts: PathBuf,
    /// Filled when the server's key is refused; russh itself only reports "unknown key".
    refused: Arc<Mutex<Option<DriverError>>>,
    server: Arc<Mutex<String>>,
}

impl client::Handler for Client {
    type Error = russh::Error;

    async fn check_server_key(&mut self, presented: &PublicKeyOrCertificate) -> Result<bool, Self::Error> {
        let refusal = match presented {
            PublicKeyOrCertificate::PublicKey { key, .. } if self.known.iter().any(|k| k.key_data() == key.key_data()) => return Ok(true),
            PublicKeyOrCertificate::PublicKey { key, .. } => {
                let fingerprint = key.fingerprint(HashAlg::Sha256).to_string();
                if self.known.is_empty() {
                    DriverError::HostKey(Box::new(HostKeyPrompt {
                        host: self.host.clone(),
                        port: self.port,
                        algorithm: key.algorithm().to_string(),
                        fingerprint,
                        key: key.to_openssh().map_err(russh::keys::Error::from)?,
                    }))
                } else {
                    fail(format!(
                        "the key of {}:{} has changed. Someone could be intercepting the connection, or the server was reinstalled. \
                         The new key's fingerprint is {fingerprint}. If the change is expected, remove the old key from {}.",
                        self.host,
                        self.port,
                        self.known_hosts.display()
                    ))
                }
            }
            PublicKeyOrCertificate::Certificate(_) => fail("the server uses a host certificate, which isn't supported yet"),
        };
        if let Ok(mut slot) = self.refused.lock() {
            *slot = Some(refusal);
        }
        Ok(false)
    }

    async fn kex_done(&mut self, _: Option<&[u8]>, _: &russh::Names, session: &mut client::Session) -> Result<(), Self::Error> {
        if let Ok(mut server) = self.server.lock() {
            let id = String::from_utf8_lossy(session.remote_sshid());
            *server = id.trim().trim_start_matches("SSH-2.0-").to_string();
        }
        Ok(())
    }
}

type Session = client::Handle<Client>;

/// Connect, check the server's key and sign in.
async fn establish(ssh: &SshConfig, known_hosts: PathBuf) -> Result<(Session, String), DriverError> {
    // known_hosts stores lower-case names
    let (host, port) = (ssh.host.trim().to_lowercase(), ssh.port);
    let known: Vec<PublicKey> = known_host_keys_path(&host, port, &known_hosts)
        .map_err(|e| fail(format!("can't read {}: {e}", known_hosts.display())))?
        .into_iter()
        .map(|(_, k)| k)
        .collect();
    let mut config = client::Config::default();
    config.nodelay = true;
    config.keepalive_interval = Some(Duration::from_secs(30));
    // ask for the kind of key we know first (like OpenSSH), or a server with several keys would look changed
    let mut algorithms = config.preferred.key.to_vec();
    algorithms.sort_by_key(|a| !known.iter().any(|k| same_kind(a, &k.algorithm())));
    config.preferred.key = algorithms.into();

    let (refused, server) = (Arc::new(Mutex::new(None)), Arc::new(Mutex::new(String::new())));
    let client = Client { host: host.clone(), port, known, known_hosts, refused: refused.clone(), server: server.clone() };
    let socket = TcpStream::connect((host.as_str(), port)).await.map_err(|e| fail(format!("can't reach {host}:{port}: {e}")))?;
    let _ = socket.set_nodelay(true);
    let mut session = client::connect_stream(Arc::new(config), socket, client).await.map_err(|e| {
        let refusal = refused.lock().ok().and_then(|mut r| r.take());
        refusal.unwrap_or_else(|| fail(format!("{host}:{port}: {e}")))
    })?;
    sign_in(&mut session, ssh).await?;
    let server = server.lock().map(|s| s.clone()).unwrap_or_default();
    Ok((session, server))
}

fn same_kind(a: &Algorithm, b: &Algorithm) -> bool {
    a == b || (a.clone().is_rsa() && b.clone().is_rsa())
}

async fn sign_in(session: &mut Session, ssh: &SshConfig) -> Result<(), DriverError> {
    let user = ssh.user.trim();
    let result = match ssh.auth {
        SshAuth::Password => {
            let first = session.authenticate_password(user, ssh.password.as_str()).await.map_err(fail)?;
            match first {
                AuthResult::Failure { remaining_methods, partial_success: false }
                    if remaining_methods.contains(&MethodKind::KeyboardInteractive) =>
                {
                    keyboard_interactive(session, user, &ssh.password).await?
                }
                other => other,
            }
        }
        SshAuth::PublicKey => {
            let key = load_key(ssh)?;
            let hash = if key.algorithm().is_rsa() { session.best_supported_rsa_hash().await.map_err(fail)?.flatten() } else { None };
            session.authenticate_publickey(user, PrivateKeyWithHashAlg::new(Arc::new(key), hash)).await.map_err(fail)?
        }
    };
    match result {
        AuthResult::Success => Ok(()),
        AuthResult::Failure { partial_success: true, .. } => {
            Err(fail("the server asks for a second sign-in step, which isn't supported yet"))
        }
        AuthResult::Failure { remaining_methods, .. } => Err(fail(rejected(ssh, user, &remaining_methods))),
    }
}

fn rejected(ssh: &SshConfig, user: &str, accepted: &MethodSet) -> String {
    let what = match ssh.auth {
        SshAuth::Password if ssh.password.is_empty() => "no password is set",
        SshAuth::Password => "the server rejected the user name or password",
        SshAuth::PublicKey => "the server rejected the private key",
    };
    let methods: Vec<&str> = accepted.iter().map(<&str>::from).collect();
    let hint = if methods.is_empty() { String::new() } else { format!("; the server accepts: {}", methods.join(", ")) };
    format!("{what} (user \"{user}\"){hint}")
}

/// Many servers offer the password only as "keyboard-interactive" (PAM). Answer that one question; anything else
/// (a one-time code, a second question) needs the user.
async fn keyboard_interactive(session: &mut Session, user: &str, password: &str) -> Result<AuthResult, DriverError> {
    let mut answered = false;
    let mut reply = session.authenticate_keyboard_interactive_start(user, None).await.map_err(fail)?;
    loop {
        let answers = match reply {
            KeyboardInteractiveAuthResponse::Success => return Ok(AuthResult::Success),
            KeyboardInteractiveAuthResponse::Failure { remaining_methods, partial_success } => {
                return Ok(AuthResult::Failure { remaining_methods, partial_success });
            }
            KeyboardInteractiveAuthResponse::InfoRequest { prompts, .. } => match prompts.as_slice() {
                [] => vec![],
                [p] if !p.echo && !answered => {
                    answered = true;
                    vec![password.to_string()]
                }
                [p, ..] => return Err(fail(format!("the server asks \"{}\", which isn't supported yet", p.prompt.trim()))),
            },
        };
        reply = session.authenticate_keyboard_interactive_respond(answers).await.map_err(fail)?;
    }
}

fn load_key(ssh: &SshConfig) -> Result<russh::keys::PrivateKey, DriverError> {
    let path = ssh.key_file.trim();
    if path.is_empty() {
        return Err(fail("no private key file is set"));
    }
    let text = std::fs::read_to_string(crate::tls::expand_home(path)).map_err(|e| fail(format!("can't read private key {path}: {e}")))?;
    let passphrase = (!ssh.password.is_empty()).then_some(ssh.password.as_str());
    russh::keys::decode_secret_key(&text, passphrase).map_err(|e| match (e, passphrase) {
        (russh::keys::Error::KeyIsEncrypted, None) => fail(format!("the private key {path} needs its passphrase")),
        (e, None) => fail(format!("can't use private key {path}: {e}")),
        (e, Some(_)) => fail(format!("can't open private key {path}; is the passphrase right? ({e})")),
    })
}

async fn listen() -> Result<(TcpListener, SocketAddr), DriverError> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.map_err(fail)?;
    let addr = listener.local_addr().map_err(fail)?;
    Ok((listener, addr))
}

/// Forward connections until nobody uses the tunnel any more.
async fn serve(session: Session, listener: TcpListener, target: (String, u16), error: LastError, mut stopped: oneshot::Receiver<()>) {
    let session = Arc::new(session);
    let mut open = JoinSet::new();
    loop {
        tokio::select! {
            _ = &mut stopped => break,
            accepted = listener.accept() => match accepted {
                Ok((socket, from)) => {
                    open.spawn(forward(session.clone(), socket, from, target.clone(), error.clone()));
                }
                Err(e) => {
                    log::warn!("SSH tunnel: {e}");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            },
            Some(_) = open.join_next() => {}
        }
    }
    drop(listener);
    // let the drivers' goodbyes through before hanging up
    let _ = tokio::time::timeout(CLOSE_TIMEOUT, async { while open.join_next().await.is_some() {} }).await;
    open.shutdown().await;
    let _ = session.disconnect(Disconnect::ByApplication, "", "en").await;
    if let Ok(session) = Arc::try_unwrap(session) {
        let _ = tokio::time::timeout(CLOSE_TIMEOUT, session).await;
    }
}

async fn forward(session: Arc<Session>, mut socket: TcpStream, from: SocketAddr, (host, port): (String, u16), error: LastError) {
    let _ = socket.set_nodelay(true);
    let channel = match session.channel_open_direct_tcpip(host.as_str(), port.into(), from.ip().to_string(), from.port().into()).await {
        Ok(c) => c,
        Err(e) => {
            let why = match e {
                russh::Error::ChannelOpenFailure(ChannelOpenFailure::ConnectFailed) => {
                    format!("the SSH server can't reach the database at {host}:{port}")
                }
                russh::Error::ChannelOpenFailure(ChannelOpenFailure::AdministrativelyProhibited) => {
                    format!("the SSH server doesn't allow forwarding to {host}:{port}")
                }
                e if session.is_closed() => format!("the SSH connection was lost ({e})"),
                e => format!("can't forward to {host}:{port}: {e}"),
            };
            log::warn!("SSH tunnel: {why}");
            if let Ok(mut slot) = error.lock() {
                *slot = Some(why);
            }
            return;
        }
    };
    if let Err(e) = tokio::io::copy_bidirectional(&mut socket, &mut channel.into_stream()).await {
        log::debug!("SSH tunnel connection ended: {e}");
    }
}

#[cfg(test)]
mod tests;
