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

use rbeaver_core::{ConnectionConfig, DriverError, HostKeyPrompt, SshAuth, SshConfig, SshQuestion};
use russh::client::{self, AuthResult, KeyboardInteractiveAuthResponse};
use russh::keys::agent::AgentIdentity;
use russh::keys::agent::client::{AgentClient, AgentStream};
use russh::keys::known_hosts::{known_host_keys_path, learn_known_hosts_path};
use russh::keys::{Algorithm, HashAlg, PrivateKeyWithHashAlg, PublicKey, PublicKeyOrCertificate};
use russh::{ChannelOpenFailure, Disconnect, MethodKind, MethodSet};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;
use tokio::task::JoinSet;

/// Reaching one server and signing in, together.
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
        for (i, hop) in ssh.jumps.iter().enumerate() {
            if hop.host.trim().is_empty() || hop.user.trim().is_empty() {
                return Err(fail(format!("jump server {} needs a host and a user name", i + 1)));
            }
        }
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
                    // the last session forwards to the database, those before it carry the next one
                    let mut jumps = Vec::new();
                    let started = match hops(&ssh, &known_hosts, &mut jumps).await {
                        Ok((session, server)) => listen().await.map(|(listener, addr)| (session, server, listener, addr)),
                        Err(e) => Err(e),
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

/// Connect to the jump servers one through the other, then to the SSH server.
async fn hops(ssh: &SshConfig, known_hosts: &Path, jumps: &mut Vec<Session>) -> Result<(Session, String), DriverError> {
    let mut hop_before = String::new();
    for hop in ssh.jumps.iter().chain([ssh]) {
        let connecting = establish(hop, &ssh.answers, known_hosts.to_path_buf(), jumps.last(), &hop_before);
        let connected = tokio::time::timeout(CONNECT_TIMEOUT, connecting)
            .await
            .map_err(|_| fail(format!("no answer from {}:{} within 20 seconds", hop.host.trim(), hop.port)))??;
        if std::ptr::eq(hop, ssh) {
            return Ok(connected);
        }
        jumps.push(connected.0);
        hop_before = hop.host.trim().to_string();
    }
    unreachable!("the chain ends with the SSH server itself")
}

trait Stream: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send {}
impl<T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send> Stream for T {}

/// Connect (through the session `via`, if any), check the server's key and sign in.
async fn establish(
    ssh: &SshConfig,
    answers: &[(String, String)],
    known_hosts: PathBuf,
    via: Option<&Session>,
    via_name: &str,
) -> Result<(Session, String), DriverError> {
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
    let socket: Box<dyn Stream> = match via {
        Some(session) => {
            let channel = session.channel_open_direct_tcpip(host.as_str(), port.into(), "127.0.0.1", 0).await;
            Box::new(channel.map_err(|e| fail(format!("{via_name} can't reach {host}:{port}: {e}")))?.into_stream())
        }
        None => {
            let socket = TcpStream::connect((host.as_str(), port)).await.map_err(|e| fail(format!("can't reach {host}:{port}: {e}")))?;
            let _ = socket.set_nodelay(true);
            Box::new(socket)
        }
    };
    let mut session = client::connect_stream(Arc::new(config), socket, client).await.map_err(|e| {
        let refusal = refused.lock().ok().and_then(|mut r| r.take());
        refusal.unwrap_or_else(|| fail(format!("{host}:{port}: {e}")))
    })?;
    sign_in(&mut session, ssh, answers).await?;
    let server = server.lock().map(|s| s.clone()).unwrap_or_default();
    Ok((session, server))
}

fn same_kind(a: &Algorithm, b: &Algorithm) -> bool {
    a == b || (a.clone().is_rsa() && b.clone().is_rsa())
}

async fn sign_in(session: &mut Session, ssh: &SshConfig, answers: &[(String, String)]) -> Result<(), DriverError> {
    let user = ssh.user.trim();
    let mut result = match ssh.auth {
        SshAuth::Password => {
            let first = session.authenticate_password(user, ssh.password.as_str()).await.map_err(fail)?;
            match first {
                AuthResult::Failure { remaining_methods, partial_success: false }
                    if remaining_methods.contains(&MethodKind::KeyboardInteractive) =>
                {
                    keyboard_interactive(session, ssh, Some(&ssh.password), answers).await?
                }
                other => other,
            }
        }
        SshAuth::PublicKey => {
            let key = load_key(ssh)?;
            let hash = if key.algorithm().is_rsa() { session.best_supported_rsa_hash().await.map_err(fail)?.flatten() } else { None };
            session.authenticate_publickey(user, PrivateKeyWithHashAlg::new(Arc::new(key), hash)).await.map_err(fail)?
        }
        SshAuth::Agent => agent_sign_in(session, user).await?,
    };
    // the first step was right and the server wants another: a one-time code, or the password
    if let AuthResult::Failure { remaining_methods, partial_success: true } = &result
        && remaining_methods.contains(&MethodKind::KeyboardInteractive)
    {
        result = keyboard_interactive(session, ssh, None, answers).await?;
    }
    match result {
        AuthResult::Success => Ok(()),
        AuthResult::Failure { partial_success: true, remaining_methods } => {
            let methods: Vec<&str> = remaining_methods.iter().map(<&str>::from).collect();
            Err(fail(format!("the server asks for another sign-in step RBeaver doesn't have ({})", methods.join(", "))))
        }
        AuthResult::Failure { remaining_methods, .. } => Err(fail(rejected(ssh, user, &remaining_methods))),
    }
}

fn rejected(ssh: &SshConfig, user: &str, accepted: &MethodSet) -> String {
    let what = match ssh.auth {
        SshAuth::Password if ssh.password.is_empty() => "no password is set",
        SshAuth::Password => "the server rejected the user name or password",
        SshAuth::PublicKey => "the server rejected the private key",
        SshAuth::Agent => "the server rejected every key of the SSH agent",
    };
    let methods: Vec<&str> = accepted.iter().map(<&str>::from).collect();
    let hint = if methods.is_empty() { String::new() } else { format!("; the server accepts: {}", methods.join(", ")) };
    format!("{what} (user \"{user}\"){hint}")
}

type Agent = AgentClient<Box<dyn AgentStream + Send + Unpin>>;

/// The running SSH agents: OpenSSH's, and PuTTY's on Windows.
async fn agents() -> Vec<Agent> {
    #[cfg(test)]
    if let Some(stream) = tests::AGENT.lock().unwrap().take() {
        return vec![AgentClient::connect(stream).dynamic()];
    }
    let mut found = Vec::new();
    #[cfg(windows)]
    {
        let pipe = std::env::var("SSH_AUTH_SOCK").ok().filter(|p| p.starts_with(r"\\.\pipe\"));
        let pipe = pipe.unwrap_or_else(|| r"\\.\pipe\openssh-ssh-agent".into());
        if let Ok(agent) = AgentClient::connect_named_pipe(pipe).await {
            found.push(agent.dynamic());
        }
        if let Ok(agent) = AgentClient::connect_pageant().await {
            found.push(agent.dynamic());
        }
    }
    #[cfg(unix)]
    if let Ok(agent) = AgentClient::connect_env().await {
        found.push(agent.dynamic());
    }
    found
}

/// Try the agents' keys one after the other.
async fn agent_sign_in(session: &mut Session, user: &str) -> Result<AuthResult, DriverError> {
    let mut agents = agents().await;
    if agents.is_empty() {
        return Err(fail("no SSH agent is running"));
    }
    let mut last = None;
    for agent in &mut agents {
        // an agent that is locked or gone doesn't keep the other one from being asked
        let keys = agent.request_identities().await.unwrap_or_default();
        for key in keys {
            let AgentIdentity::PublicKey { key, .. } = key else { continue };
            let hash = if key.algorithm().is_rsa() { session.best_supported_rsa_hash().await.map_err(fail)?.flatten() } else { None };
            // servers hang up after a few wrong keys (OpenSSH: 6)
            let tried = session.authenticate_publickey_with(user, key, hash, agent).await;
            let result = tried.map_err(|e| fail(format!("the server ended the sign-in while the agent's keys were tried ({e})")))?;
            if !matches!(result, AuthResult::Failure { partial_success: false, .. }) {
                return Ok(result);
            }
            last = Some(result);
        }
    }
    last.ok_or_else(|| fail("the SSH agent has no keys; add one with ssh-add"))
}

/// Whether a question is about a code that changes, not the password.
fn asks_for_code(prompt: &str) -> bool {
    let p = prompt.to_lowercase();
    ["code", "otp", "token", "verification", "one-time", "authenticator"].iter().any(|w| p.contains(w))
}

/// Answer the server's questions: the first hidden one with the password (many servers ask for it only this way, PAM),
/// the others, such as a one-time code, with what the user answered. Without an answer yet the attempt ends with the
/// question, and is made again once the user has answered.
async fn keyboard_interactive(
    session: &mut Session,
    ssh: &SshConfig,
    mut password: Option<&str>,
    answers: &[(String, String)],
) -> Result<AuthResult, DriverError> {
    let user = ssh.user.trim();
    let question = |prompt: &str, echo: bool, rejected: bool| SshQuestion {
        user: user.into(),
        host: ssh.host.trim().into(),
        port: ssh.port,
        prompt: prompt.trim().into(),
        echo,
        rejected,
    };
    let mut used: Option<SshQuestion> = None;
    let mut reply = session.authenticate_keyboard_interactive_start(user, None).await.map_err(fail)?;
    loop {
        let answers = match reply {
            KeyboardInteractiveAuthResponse::Success => return Ok(AuthResult::Success),
            KeyboardInteractiveAuthResponse::Failure { remaining_methods, partial_success } => {
                return match used {
                    Some(q) if !partial_success => Err(DriverError::SshQuestion(Box::new(SshQuestion { rejected: true, ..q }))),
                    _ => Ok(AuthResult::Failure { remaining_methods, partial_success }),
                };
            }
            KeyboardInteractiveAuthResponse::InfoRequest { prompts, .. } => {
                let mut out = Vec::new();
                for p in prompts {
                    if !p.echo
                        && !asks_for_code(&p.prompt)
                        && let Some(password) = password.take()
                    {
                        out.push(password.to_string());
                        continue;
                    }
                    let q = question(&p.prompt, p.echo, false);
                    // asked again in the same attempt: the answer was wrong
                    let again = used.as_ref().is_some_and(|u| u.key() == q.key());
                    match answers.iter().find(|(key, _)| *key == q.key()) {
                        Some((_, answer)) if !again => out.push(answer.clone()),
                        _ => return Err(DriverError::SshQuestion(Box::new(SshQuestion { rejected: again, ..q }))),
                    }
                    used = Some(q);
                }
                out
            }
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
