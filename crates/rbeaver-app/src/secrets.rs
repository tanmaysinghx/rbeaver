//! Connection passwords live in the OS keychain (Secret Service / Keychain / Credential
//! Manager), never in `connections.toml`. Tests use the in-memory store.

use std::collections::HashMap;

const SERVICE: &str = "dev.artcraft.rbeaver";
/// Keychain service used while the project was called Rowcraft; read once and moved over.
const LEGACY_SERVICE: &str = "dev.artcraft.rowcraft";

/// Where a connection's SSH password or key passphrase is kept, next to its database password.
pub fn ssh_key(conn_id: &str) -> String {
    format!("{conn_id}.ssh")
}

/// The password or passphrase of one SSH server of a connection.
pub struct SshSecret<'a> {
    pub password: &'a mut String,
    pub save: bool,
}

/// Every SSH server of a connection with the name of its secret. Those of jump servers go by address, so that removing
/// one doesn't mix up the others.
pub fn ssh_secrets(cfg: &mut rbeaver_core::ConnectionConfig) -> Vec<(String, SshSecret<'_>)> {
    let main = ssh_key(&cfg.id);
    let ssh = &mut cfg.ssh;
    let mut all = Vec::with_capacity(1 + ssh.jumps.len());
    for jump in &mut ssh.jumps {
        let key = format!("{main}.{}@{}:{}", jump.user.trim(), jump.host.trim(), jump.port);
        all.push((key, SshSecret { password: &mut jump.password, save: jump.save_credentials }));
    }
    all.push((main, SshSecret { password: &mut ssh.password, save: ssh.save_credentials }));
    all
}

pub trait SecretStore {
    fn get(&self, conn_id: &str) -> Option<String>;
    fn set(&mut self, conn_id: &str, password: &str) -> Result<(), String>;
    fn delete(&mut self, conn_id: &str);
    /// Shown in the connection dialog.
    fn label(&self) -> &'static str;
}

/// The platform keychain.
pub struct Keychain;

impl SecretStore for Keychain {
    fn get(&self, conn_id: &str) -> Option<String> {
        match keyring::Entry::new(SERVICE, conn_id).and_then(|e| e.get_password()) {
            Ok(p) => Some(p),
            Err(keyring::Error::NoEntry) => migrate_legacy(conn_id),
            Err(e) => {
                log::warn!("keychain read failed: {e}");
                None
            }
        }
    }

    fn set(&mut self, conn_id: &str, password: &str) -> Result<(), String> {
        keyring::Entry::new(SERVICE, conn_id).and_then(|e| e.set_password(password)).map_err(|e| e.to_string())
    }

    fn delete(&mut self, conn_id: &str) {
        if let Ok(e) = keyring::Entry::new(SERVICE, conn_id) {
            let _ = e.delete_credential();
        }
    }

    fn label(&self) -> &'static str {
        "Saved in the OS keychain"
    }
}

fn migrate_legacy(conn_id: &str) -> Option<String> {
    let old = keyring::Entry::new(LEGACY_SERVICE, conn_id).ok()?;
    let password = old.get_password().ok()?;
    match keyring::Entry::new(SERVICE, conn_id).and_then(|e| e.set_password(&password)) {
        Ok(()) => {
            let _ = old.delete_credential();
        }
        Err(e) => log::warn!("can't move keychain entry to {SERVICE}: {e}"),
    }
    Some(password)
}

/// Passwords kept for the lifetime of the process only.
#[derive(Default)]
pub struct Memory(HashMap<String, String>);

impl SecretStore for Memory {
    fn get(&self, conn_id: &str) -> Option<String> {
        self.0.get(conn_id).cloned()
    }

    fn set(&mut self, conn_id: &str, password: &str) -> Result<(), String> {
        self.0.insert(conn_id.to_string(), password.to_string());
        Ok(())
    }

    fn delete(&mut self, conn_id: &str) {
        self.0.remove(conn_id);
    }

    fn label(&self) -> &'static str {
        "Kept for this session only"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_store_round_trips() {
        let mut m = Memory::default();
        assert_eq!(m.get("c1"), None);
        m.set("c1", "pw").unwrap();
        assert_eq!(m.get("c1").as_deref(), Some("pw"));
        m.delete("c1");
        assert_eq!(m.get("c1"), None);
    }
}
