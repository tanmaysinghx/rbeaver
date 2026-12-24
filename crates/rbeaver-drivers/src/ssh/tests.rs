//! Tunnels against a real SSH server (russh's own) running inside the test process.

use std::borrow::Cow;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};

use rbeaver_core::Engine;
use russh::keys::ssh_key::private::{Ed25519Keypair, RsaKeypair};
use russh::keys::ssh_key::{LineEnding, PrivateKey};
use russh::server::{self, Auth, ChannelOpenHandle, Msg, VerifiedPublicKey};
use russh::{Channel, server::Session as ServerSession};

use super::*;

const PASSWORD: &str = "s3cret";
/// A name only the SSH server can resolve, so a test passes only if the traffic really went through it.
const DB_HOST: &str = "db.internal";

fn ed25519(seed: u8) -> PrivateKey {
    PrivateKey::from(Ed25519Keypair::from_seed(&[seed; 32]))
}

#[derive(Clone)]
struct TestServer {
    /// Where `DB_HOST` really is.
    db: SocketAddr,
    user_key: Option<PublicKey>,
    /// Offer the password only as a keyboard-interactive question, like many PAM set-ups.
    only_interactive: bool,
    /// After the password, ask for this one-time code.
    code: Option<&'static str>,
}

/// Stands in for the user's SSH agent.
pub(super) static AGENT: Mutex<Option<tokio::io::DuplexStream>> = Mutex::new(None);

impl TestServer {
    fn new(db: SocketAddr) -> Self {
        Self { db, user_key: None, only_interactive: false, code: None }
    }

    /// Serve in the background with the given host keys; returns the port.
    fn start(self, host_keys: Vec<PrivateKey>) -> u16 {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut config = server::Config::default();
        config.keys = host_keys;
        config.auth_rejection_time = Duration::from_millis(1);
        let config = Arc::new(config);
        std::thread::spawn(move || {
            tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async move {
                let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
                tx.send(listener.local_addr().unwrap().port()).unwrap();
                loop {
                    let (socket, _) = listener.accept().await.unwrap();
                    let (config, handler) = (config.clone(), self.clone());
                    tokio::spawn(async move {
                        if let Ok(session) = server::run_stream(config, socket, handler).await {
                            let _ = session.await;
                        }
                    });
                }
            });
        });
        rx.recv().unwrap()
    }
}

impl server::Handler for TestServer {
    type Error = russh::Error;

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        let right = !self.only_interactive && user == "deploy" && password == PASSWORD;
        Ok(match self.code {
            Some(_) if right => Auth::Reject {
                proceed_with_methods: Some(MethodSet::from([MethodKind::KeyboardInteractive].as_slice())),
                partial_success: true,
            },
            None if right => Auth::Accept,
            _ => Auth::reject(),
        })
    }

    async fn auth_keyboard_interactive<'a>(
        &'a mut self,
        user: &str,
        _: &str,
        response: Option<server::Response<'a>>,
    ) -> Result<Auth, Self::Error> {
        if let Some(code) = self.code {
            return Ok(match response.map(|mut r| r.next()) {
                None => Auth::Partial {
                    name: "".into(),
                    instructions: "".into(),
                    prompts: Cow::Owned(vec![("Verification code: ".into(), false)]),
                },
                Some(Some(p)) if p == code.as_bytes() => Auth::Accept,
                Some(_) => Auth::reject(),
            });
        }
        if !self.only_interactive {
            return Ok(Auth::reject());
        }
        Ok(match response.map(|mut r| r.next()) {
            None => Auth::Partial { name: "".into(), instructions: "".into(), prompts: Cow::Owned(vec![("Password: ".into(), false)]) },
            Some(Some(p)) if user == "deploy" && p == PASSWORD.as_bytes() => Auth::Accept,
            Some(_) => Auth::reject(),
        })
    }

    async fn auth_publickey(&mut self, user: &str, key: VerifiedPublicKey<'_>) -> Result<Auth, Self::Error> {
        let ok = user == "deploy" && self.user_key.as_ref().is_some_and(|k| k.key_data() == key.public_key.key_data());
        Ok(if ok { Auth::Accept } else { Auth::reject() })
    }

    async fn channel_open_direct_tcpip(
        &mut self,
        channel: Channel<Msg>,
        host: &str,
        _port: u32,
        _: &str,
        _: u32,
        reply: ChannelOpenHandle,
        _: &mut ServerSession,
    ) -> Result<(), Self::Error> {
        if host != DB_HOST {
            reply.reject(ChannelOpenFailure::AdministrativelyProhibited).await;
            return Ok(());
        }
        match TcpStream::connect(self.db).await {
            Ok(mut db) => {
                reply.accept().await;
                tokio::spawn(async move {
                    let _ = tokio::io::copy_bidirectional(&mut channel.into_stream(), &mut db).await;
                });
            }
            Err(_) => reply.reject(ChannelOpenFailure::ConnectFailed).await,
        }
        Ok(())
    }
}

/// Echoes every connection.
fn echo_server() -> SocketAddr {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for s in listener.incoming().flatten() {
            std::thread::spawn(move || std::io::copy(&mut &s, &mut &s));
        }
    });
    addr
}

struct Files(PathBuf);

impl Files {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("rbeaver-ssh-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn known_hosts(&self) -> PathBuf {
        self.0.join("ssh").join("known_hosts")
    }

    fn write(&self, name: &str, text: &str) -> String {
        let p = self.0.join(name);
        std::fs::write(&p, text).unwrap();
        p.to_string_lossy().into_owned()
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn config(ssh_port: u16) -> ConnectionConfig {
    let mut c = ConnectionConfig::new("t", Engine::Postgres);
    c.host = DB_HOST.into();
    c.ssh = SshConfig {
        enabled: true,
        host: "127.0.0.1".into(),
        port: ssh_port,
        user: "deploy".into(),
        password: PASSWORD.into(),
        ..Default::default()
    };
    c
}

/// Open the tunnel, accepting the host key the way the user would.
fn open_trusted(c: &ConnectionConfig, known_hosts: &Path) -> Result<Tunnel, DriverError> {
    match Tunnel::open(c, known_hosts) {
        Err(DriverError::HostKey(key)) => {
            trust(&key, known_hosts).unwrap();
            Tunnel::open(c, known_hosts)
        }
        other => other,
    }
}

fn error(r: Result<Tunnel, DriverError>) -> String {
    match r {
        Ok(_) => panic!("expected an error"),
        Err(e) => e.to_string(),
    }
}

fn round_trip(addr: SocketAddr, text: &[u8]) {
    let mut s = std::net::TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    s.write_all(text).unwrap();
    let mut back = vec![0; text.len()];
    s.read_exact(&mut back).unwrap();
    assert_eq!(back, text);
}

#[test]
fn forwards_several_connections_and_closes_with_its_owner() {
    let files = Files::new("forward");
    let port = TestServer::new(echo_server()).start(vec![ed25519(1)]);
    let tunnel = open_trusted(&config(port), &files.known_hosts()).unwrap();
    assert!(tunnel.server().contains("russh"), "server version: {}", tunnel.server());
    assert!(tunnel.addr().ip().is_loopback(), "never reachable from other machines");
    round_trip(tunnel.addr(), b"first");
    round_trip(tunnel.addr(), &vec![7; 300_000]);
    let addr = tunnel.addr();
    drop(tunnel);
    let closed = (0..50).any(|_| {
        std::thread::sleep(Duration::from_millis(50));
        std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(500)).is_err()
    });
    assert!(closed, "the local port must close with the tunnel");
}

#[test]
fn unknown_host_keys_ask_and_changed_ones_are_refused() {
    let files = Files::new("hostkey");
    let known_hosts = files.known_hosts();
    let port = TestServer::new(echo_server()).start(vec![ed25519(1)]);
    let c = config(port);
    let Err(DriverError::HostKey(key)) = Tunnel::open(&c, &known_hosts) else { panic!("an unknown key must be confirmed first") };
    assert_eq!((key.host.as_str(), key.port, key.algorithm.as_str()), ("127.0.0.1", port, "ssh-ed25519"));
    assert_eq!(key.fingerprint, ed25519(1).public_key().fingerprint(HashAlg::Sha256).to_string());
    assert!(!known_hosts.exists(), "nothing is trusted before the user says so");
    trust(&key, &known_hosts).unwrap();
    trust(&key, &known_hosts).unwrap();
    assert_eq!(std::fs::read_to_string(&known_hosts).unwrap().lines().filter(|l| !l.is_empty()).count(), 1);
    Tunnel::open(&c, &known_hosts).unwrap();

    // a different key for the same name, of the same or of another kind, is never a mere "unknown" one
    let other = ed25519(2).public_key().to_openssh().unwrap();
    std::fs::write(&known_hosts, format!("[127.0.0.1]:{port} {other}\n")).unwrap();
    assert!(error(Tunnel::open(&c, &known_hosts)).contains("has changed"));
    let rsa = PrivateKey::from(RsaKeypair::random(&mut rand::rng(), 2048).unwrap());
    std::fs::write(&known_hosts, format!("[127.0.0.1]:{port} {}\n", rsa.public_key().to_openssh().unwrap())).unwrap();
    assert!(error(Tunnel::open(&c, &known_hosts)).contains("has changed"));

    // a server with several keys is recognised by the one we know, even if another is usually preferred
    let port = TestServer::new(echo_server()).start(vec![ed25519(3), rsa.clone()]);
    std::fs::write(&known_hosts, format!("[127.0.0.1]:{port} {}\n", rsa.public_key().to_openssh().unwrap())).unwrap();
    Tunnel::open(&config(port), &known_hosts).unwrap();
}

#[test]
fn passwords_work_directly_and_as_a_question() {
    let files = Files::new("password");
    let port = TestServer::new(echo_server()).start(vec![ed25519(1)]);
    let mut c = config(port);
    c.ssh.password = "wrong".into();
    assert!(error(open_trusted(&c, &files.known_hosts())).contains("rejected the user name or password"));

    let port = TestServer { only_interactive: true, ..TestServer::new(echo_server()) }.start(vec![ed25519(1)]);
    let mut c = config(port);
    round_trip(open_trusted(&c, &files.known_hosts()).unwrap().addr(), b"hello");
    c.ssh.password = "wrong".into();
    let e = error(Tunnel::open(&c, &files.known_hosts()));
    assert!(e.starts_with("SSH tunnel:"), "{e}");
}

#[test]
fn private_keys_with_and_without_passphrase() {
    let files = Files::new("keys");
    let user_key = ed25519(9);
    let port = TestServer { user_key: Some(user_key.public_key().clone()), ..TestServer::new(echo_server()) }.start(vec![ed25519(1)]);
    let mut c = config(port);
    c.ssh.auth = SshAuth::PublicKey;
    c.ssh.password.clear();
    c.ssh.key_file = files.write("plain", &user_key.to_openssh(LineEnding::LF).unwrap());
    round_trip(open_trusted(&c, &files.known_hosts()).unwrap().addr(), b"hello");

    let locked = user_key.encrypt(&mut rand::rng(), "open sesame").unwrap();
    c.ssh.key_file = files.write("locked", &locked.to_openssh(LineEnding::LF).unwrap());
    assert!(error(Tunnel::open(&c, &files.known_hosts())).contains("needs its passphrase"));
    c.ssh.password = "nope".into();
    assert!(error(Tunnel::open(&c, &files.known_hosts())).contains("is the passphrase right?"));
    c.ssh.password = "open sesame".into();
    round_trip(Tunnel::open(&c, &files.known_hosts()).unwrap().addr(), b"hello");

    c.ssh.password.clear();
    c.ssh.key_file = files.write("stranger", &ed25519(8).to_openssh(LineEnding::LF).unwrap());
    assert!(error(Tunnel::open(&c, &files.known_hosts())).contains("rejected the private key"));
    c.ssh.key_file = files.0.join("missing").to_string_lossy().into_owned();
    assert!(error(Tunnel::open(&c, &files.known_hosts())).contains("can't read private key"));
}

/// RSA keys need their signature hash agreed with the server.
#[test]
fn rsa_private_keys_sign_in() {
    let files = Files::new("rsa");
    let user_key = PrivateKey::from(RsaKeypair::random(&mut rand::rng(), 2048).unwrap());
    let port = TestServer { user_key: Some(user_key.public_key().clone()), ..TestServer::new(echo_server()) }.start(vec![ed25519(1)]);
    let mut c = config(port);
    c.ssh.auth = SshAuth::PublicKey;
    c.ssh.password.clear();
    c.ssh.key_file = files.write("id_rsa", &user_key.to_openssh(LineEnding::LF).unwrap());
    round_trip(open_trusted(&c, &files.known_hosts()).unwrap().addr(), b"hello");
}

/// The code is asked for, a wrong one is asked for again, the right one opens the tunnel.
#[test]
fn one_time_codes_are_asked_for() {
    let files = Files::new("code");
    let port = TestServer { code: Some("424242"), ..TestServer::new(echo_server()) }.start(vec![ed25519(1)]);
    let mut c = config(port);
    let ask = |r: Result<Tunnel, DriverError>| match r {
        Err(DriverError::SshQuestion(q)) => *q,
        Err(e) => panic!("{e}"),
        Ok(_) => panic!("signed in without the code"),
    };
    let q = ask(open_trusted(&c, &files.known_hosts()));
    assert_eq!((q.prompt.as_str(), q.echo, q.rejected), ("Verification code:", false, false));
    c.ssh.answers = vec![(q.key(), "1".into())];
    assert!(ask(Tunnel::open(&c, &files.known_hosts())).rejected);
    c.ssh.answers = vec![(q.key(), "424242".into())];
    round_trip(Tunnel::open(&c, &files.known_hosts()).unwrap().addr(), b"hello");
}

/// The way leads over a jump server: only it can resolve the name of the SSH server.
#[test]
fn jump_servers_carry_the_connection() {
    let files = Files::new("jump");
    let last = TestServer::new(echo_server()).start(vec![ed25519(2)]);
    let jump = TestServer::new(SocketAddr::from(([127, 0, 0, 1], last))).start(vec![ed25519(1)]);
    let mut c = config(last);
    c.ssh.jumps = vec![SshConfig { port: jump, ..c.ssh.clone() }];
    c.ssh.host = DB_HOST.into();
    let known = files.known_hosts();
    // both servers' keys are asked about, one after the other
    let mut hosts = Vec::new();
    let tunnel = loop {
        match Tunnel::open(&c, &known) {
            Err(DriverError::HostKey(key)) if hosts.len() < 2 => {
                trust(&key, &known).unwrap();
                hosts.push(key.host);
            }
            other => break other.unwrap(),
        }
    };
    assert_eq!(hosts, ["127.0.0.1", DB_HOST]);
    round_trip(tunnel.addr(), b"hello");

    c.ssh.host = "elsewhere".into();
    assert!(error(Tunnel::open(&c, &known)).contains("127.0.0.1 can't reach elsewhere"));
    c.ssh.jumps[0].user.clear();
    assert!(error(Tunnel::open(&c, &known)).contains("jump server 1 needs"));
}

/// An agent with two keys, the second of which the server takes.
#[test]
fn the_agents_keys_sign_in() {
    use russh::keys::agent::{client::AgentClient, server};
    #[derive(Clone)]
    struct Willing;
    impl server::Agent for Willing {}
    let files = Files::new("agent");
    let (wrong, right) = (ed25519(8), ed25519(9));
    let port = TestServer { user_key: Some(right.public_key().clone()), ..TestServer::new(echo_server()) }.start(vec![ed25519(1)]);
    let runtime = || tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let mut ends = Vec::new();
    let mut served = Vec::new();
    for _ in 0..3 {
        let (ours, theirs) = tokio::io::duplex(64 * 1024);
        ends.push(ours);
        served.push(Ok(theirs));
    }
    std::thread::spawn(move || {
        runtime().block_on(async {
            server::serve(futures_util::stream::iter(served), Willing).await.unwrap();
            std::future::pending::<()>().await
        })
    });
    runtime().block_on(async {
        let mut agent = AgentClient::connect(ends.pop().unwrap());
        agent.add_identity(&wrong, &[]).await.unwrap();
        agent.add_identity(&right, &[]).await.unwrap();
    });
    let mut c = config(port);
    c.ssh.auth = SshAuth::Agent;
    c.ssh.password.clear();
    *AGENT.lock().unwrap() = ends.pop();
    let tunnel = open_trusted(&c, &files.known_hosts()).unwrap();
    round_trip(tunnel.addr(), b"hello");
}

#[test]
fn missing_settings_and_unreachable_servers_are_explained() {
    let files = Files::new("errors");
    let mut c = config(1);
    c.ssh.host.clear();
    assert!(error(Tunnel::open(&c, &files.known_hosts())).contains("host isn't set"));
    c.ssh.host = "127.0.0.1".into();
    c.ssh.user.clear();
    assert!(error(Tunnel::open(&c, &files.known_hosts())).contains("user name isn't set"));
    c.ssh.user = "deploy".into();
    // bound but not listening: nobody else gets the port while the test runs
    let closed = tokio::net::TcpSocket::new_v4().unwrap();
    closed.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let free = closed.local_addr().unwrap().port();
    c.ssh.port = free;
    assert!(error(Tunnel::open(&c, &files.known_hosts())).contains("can't reach 127.0.0.1"));
}

/// Just enough PostgreSQL to accept a session; notes whether the client said goodbye.
fn fake_postgres(goodbye: Arc<AtomicBool>) -> SocketAddr {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for mut s in listener.incoming().flatten() {
            let goodbye = goodbye.clone();
            std::thread::spawn(move || -> std::io::Result<()> {
                loop {
                    let mut head = [0; 8];
                    s.read_exact(&mut head)?;
                    let (len, code) =
                        (u32::from_be_bytes(head[..4].try_into().unwrap()), u32::from_be_bytes(head[4..].try_into().unwrap()));
                    s.read_exact(&mut vec![0; len as usize - 8])?;
                    if code == 80_877_103 {
                        s.write_all(b"N")?; // no TLS here
                        continue;
                    }
                    s.write_all(b"R\0\0\0\x08\0\0\0\0Z\0\0\0\x05I")?;
                    break;
                }
                let mut rest = Vec::new();
                s.read_to_end(&mut rest)?;
                goodbye.store(rest == b"X\0\0\0\x04", Ordering::SeqCst);
                Ok(())
            });
        }
    });
    addr
}

#[test]
fn a_driver_connects_through_the_tunnel() {
    let files = Files::new("driver");
    let goodbye = Arc::new(AtomicBool::new(false));
    let port = TestServer::new(fake_postgres(goodbye.clone())).start(vec![ed25519(1)]);
    let c = config(port);
    drop(open_trusted(&c, &files.known_hosts()).unwrap());
    let driver = crate::connect_via(&c, &files.known_hosts()).unwrap();
    drop(driver);
    let said = (0..60).any(|_| {
        std::thread::sleep(Duration::from_millis(50));
        goodbye.load(Ordering::SeqCst)
    });
    assert!(said, "the session must be closed properly before the tunnel goes away");
}

#[test]
fn an_unreachable_database_is_blamed_on_the_right_hop() {
    let files = Files::new("nodb");
    // Bound but not listening, so it refuses connections. The port must stay taken: once released, another test's server
    // may get it, and the driver would wait for an answer from that one.
    let nowhere = tokio::net::TcpSocket::new_v4().unwrap();
    nowhere.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let port = TestServer::new(nowhere.local_addr().unwrap()).start(vec![ed25519(1)]);
    let mut c = config(port);
    drop(open_trusted(&c, &files.known_hosts()).unwrap());
    let reason = |c: &ConnectionConfig| crate::connect_via(c, &files.known_hosts()).err().unwrap().to_string();
    assert_eq!(reason(&c), "SSH tunnel: the SSH server can't reach the database at db.internal:5432");
    c.host = "elsewhere".into();
    assert_eq!(reason(&c), "SSH tunnel: the SSH server doesn't allow forwarding to elsewhere:5432");
    c.host = DB_HOST.into();
    c.engine = Engine::MySql;
    assert_eq!(reason(&c), "SSH tunnel: the SSH server can't reach the database at db.internal:5432");
}

#[test]
fn mysql_refuses_verify_full_it_could_not_honour() {
    let files = Files::new("mysqltls");
    let port = TestServer::new(echo_server()).start(vec![ed25519(1)]);
    let mut c = config(port);
    c.engine = Engine::MySql;
    c.ssl.mode = rbeaver_core::SslMode::VerifyFull;
    drop(open_trusted(&c, &files.known_hosts()).unwrap());
    let e = crate::connect_via(&c, &files.known_hosts()).err().unwrap().to_string();
    assert!(e.contains("verify-ca"), "{e}");
}
