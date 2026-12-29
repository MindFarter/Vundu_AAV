//! Who may use the page: one owner, with a password, and then a passkey once one has been added.
use crate::film::Result;
use crate::library::{random_id, write_safely};
use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use argon2::Argon2;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};
use webauthn_rs::prelude::*;

const WEEK: Duration = Duration::from_secs(7 * 86400);
const MINUTES: Duration = Duration::from_secs(5 * 60);

#[derive(Clone, Serialize, Deserialize)]
struct Key {
    id: String,
    name: String,
    key: Passkey,
}

#[derive(Clone, Serialize, Deserialize)]
struct Account {
    password: String,
    user: Uuid,
    /// The address the passkeys belong to, such as https://films.example.com. Set by the first one.
    address: Option<String>,
    keys: Vec<Key>,
}

#[derive(Default)]
struct Inner {
    account: Option<Account>,
    /// Shown in the terminal, so only the person who started the server can become its owner.
    code: String,
    sessions: HashMap<String, Instant>,
    /// Passkey questions waiting for an answer.
    adding: Option<(PasskeyRegistration, Instant)>,
    asking: HashMap<String, (PasskeyAuthentication, Instant)>,
}

pub struct Login {
    file: PathBuf,
    inner: Mutex<Inner>,
    /// One password is checked at a time, and wrong ones are slow, so guessing takes for ever.
    door: tokio::sync::Mutex<()>,
}

pub enum Next {
    In(String),
    /// The password was right. Now the passkey: a ticket, and the question for the browser.
    Passkey(String, Value),
}

fn hash(p: &str) -> Result<String> {
    Argon2::default().hash_password(p.as_bytes()).map(|h| h.to_string()).map_err(|e| format!("The password could not be kept: {e}"))
}

fn check_new(p: &str) -> Result<()> {
    if p.chars().count() < 10 { Err("Use at least 10 characters. A few words together make a good password.".into()) } else if p.len() > 1000 { Err("That password is too long.".into()) } else { Ok(()) }
}

fn webauthn(address: &str) -> Result<Webauthn> {
    const NO: &str = "Passkeys need this page to be open at https://, or at http://localhost.";
    let url = Url::parse(address).map_err(|_| NO)?;
    let host = url.domain().ok_or(NO)?;
    if url.scheme() != "https" && host != "localhost" {
        return Err(NO.into());
    }
    WebauthnBuilder::new(host, &url).map(|b| b.rp_name("Vundu_AAV")).and_then(|b| b.build()).map_err(|_| NO.into())
}

impl Login {
    pub fn open(file: PathBuf) -> Result<Self> {
        let account = match std::fs::read(&file) {
            Ok(d) => Some(serde_json::from_slice(&d).map_err(|e| format!("{} is damaged: {e}. To set a new password: vundu-aav reset-login", file.display()))?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            // Anything else must not look like a new server, or anyone could take it over.
            Err(e) => return Err(format!("{} could not be read: {e}", file.display())),
        };
        let code = random_id()[..8].to_uppercase();
        Ok(Login { file, inner: Mutex::new(Inner { account, code, ..Default::default() }), door: Default::default() })
    }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// The code for setting up, while there is no owner.
    pub fn code(&self) -> Option<String> {
        let i = self.inner();
        i.account.is_none().then(|| i.code.clone())
    }
    fn save(&self, a: &Account) -> Result<()> {
        write_safely(&self.file, &serde_json::to_vec_pretty(a).map_err(|e| e.to_string())?)
    }
    fn session(i: &mut Inner) -> String {
        i.sessions.retain(|_, t| t.elapsed() < WEEK);
        let s = random_id() + &random_id();
        i.sessions.insert(s.clone(), Instant::now());
        s
    }
    pub fn is_in(&self, session: Option<&str>) -> bool {
        session.is_some_and(|s| self.inner().sessions.get(s).is_some_and(|t| t.elapsed() < WEEK))
    }
    pub fn leave(&self, session: Option<&str>) {
        if let Some(s) = session {
            self.inner().sessions.remove(s);
        }
    }

    pub async fn set_up(&self, code: &str, password: &str) -> Result<String> {
        let _door = self.door.lock().await;
        if self.inner().account.is_some() {
            return Err("This server already has an owner.".into());
        }
        if !same(code.trim().to_uppercase().as_bytes(), self.inner().code.as_bytes()) {
            tokio::time::sleep(Duration::from_secs(1)).await;
            return Err("That is not the setup code. It is in the terminal, or in: docker compose logs".into());
        }
        check_new(password)?;
        let password = password.to_string();
        let a = Account { password: tokio::task::spawn_blocking(move || hash(&password)).await.map_err(|e| e.to_string())??, user: Uuid::new_v4(), address: None, keys: vec![] };
        self.save(&a)?;
        let mut i = self.inner();
        i.account = Some(a);
        Ok(Self::session(&mut i))
    }

    async fn right(&self, password: &str) -> Result<()> {
        let _door = self.door.lock().await;
        let hash = self.inner().account.as_ref().map(|a| a.password.clone()).ok_or("This server has no owner yet.")?;
        let p = password.to_string();
        let ok = p.len() <= 1000 && tokio::task::spawn_blocking(move || argon2::password_hash::phc::PasswordHash::new(&hash).is_ok_and(|h| Argon2::default().verify_password(p.as_bytes(), &h).is_ok())).await.unwrap_or(false);
        if ok {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
        Err("That password is not right.".into())
    }

    pub async fn enter(&self, password: &str) -> Result<Next> {
        self.right(password).await?;
        let mut i = self.inner();
        let a = i.account.clone().ok_or("This server has no owner yet.")?;
        let Some(address) = a.address.as_ref().filter(|_| !a.keys.is_empty()) else { return Ok(Next::In(Self::session(&mut i))) };
        let keys: Vec<Passkey> = a.keys.iter().map(|k| k.key.clone()).collect();
        let (question, state) = webauthn(address)?.start_passkey_authentication(&keys).map_err(|e| e.to_string())?;
        i.asking.retain(|_, q| q.1.elapsed() < MINUTES);
        let ticket = random_id();
        i.asking.insert(ticket.clone(), (state, Instant::now()));
        let mut q = json!(question);
        q["address"] = json!(address);
        Ok(Next::Passkey(ticket, q))
    }

    pub fn answer(&self, ticket: &str, answer: PublicKeyCredential) -> Result<String> {
        let mut i = self.inner();
        let (state, asked) = i.asking.remove(ticket).ok_or("That took too long. Sign in again.")?;
        if asked.elapsed() > MINUTES {
            return Err("That took too long. Sign in again.".into());
        }
        let mut a = i.account.clone().ok_or("This server has no owner yet.")?;
        let r = webauthn(a.address.as_deref().unwrap_or(""))?.finish_passkey_authentication(&answer, &state).map_err(|_| "That passkey was not accepted.")?;
        let mut changed = false;
        for k in &mut a.keys {
            changed |= k.key.update_credential(&r) == Some(true);
        }
        if changed {
            self.save(&a)?;
            i.account = Some(a);
        }
        Ok(Self::session(&mut i))
    }

    /// Starts adding a passkey. `address` is where the page is open.
    pub fn add(&self, address: &str) -> Result<Value> {
        let mut i = self.inner();
        let a = i.account.as_ref().ok_or("This server has no owner yet.")?;
        if let Some(old) = a.address.as_deref().filter(|&old| old != address && !a.keys.is_empty()) {
            return Err(format!("Your other passkeys belong to {old}. Open the page there to add another."));
        }
        let not = a.keys.iter().map(|k| k.key.cred_id().clone()).collect();
        let (question, state) = webauthn(address)?.start_passkey_registration(a.user, "owner", "Owner", Some(not)).map_err(|e| e.to_string())?;
        i.adding = Some((state, Instant::now()));
        Ok(json!(question))
    }

    pub fn added(&self, address: &str, name: &str, answer: RegisterPublicKeyCredential) -> Result<()> {
        let mut i = self.inner();
        let (state, _) = i.adding.take().filter(|a| a.1.elapsed() < MINUTES).ok_or("That took too long. Try again.")?;
        let key = webauthn(address)?.finish_passkey_registration(&answer, &state).map_err(|_| "That passkey was not accepted.")?;
        let mut a = i.account.clone().ok_or("This server has no owner yet.")?;
        let name = name.trim().chars().take(60).collect::<String>();
        a.address = Some(address.into());
        a.keys.push(Key { id: random_id(), name: if name.is_empty() { "Passkey".into() } else { name }, key });
        self.save(&a)?;
        i.account = Some(a);
        Ok(())
    }

    /// Taking a key away or changing the password asks for the password again, and signs everyone else out.
    pub async fn remove(&self, password: &str, id: &str, keep: Option<&str>) -> Result<()> {
        self.right(password).await?;
        self.change(keep, |a| {
            a.keys.retain(|k| k.id != id);
            Ok(())
        })
    }
    pub async fn new_password(&self, old: &str, new: &str, keep: Option<&str>) -> Result<()> {
        check_new(new)?;
        self.right(old).await?;
        let p = new.to_string();
        let h = tokio::task::spawn_blocking(move || hash(&p)).await.map_err(|e| e.to_string())??;
        self.change(keep, |a| {
            a.password = h;
            Ok(())
        })
    }
    fn change(&self, keep: Option<&str>, f: impl FnOnce(&mut Account) -> Result<()>) -> Result<()> {
        let mut i = self.inner();
        let mut a = i.account.clone().ok_or("This server has no owner yet.")?;
        f(&mut a)?;
        self.save(&a)?;
        i.account = Some(a);
        i.sessions.retain(|s, _| Some(s.as_str()) == keep);
        i.asking.clear();
        Ok(())
    }

    pub fn about(&self, session: Option<&str>) -> Value {
        let inside = self.is_in(session);
        let i = self.inner();
        let keys = i.account.iter().flat_map(|a| &a.keys).map(|k| json!({ "id": k.id, "name": k.name })).collect::<Vec<_>>();
        json!({ "setup": i.account.is_none(), "in": inside, "keys": if inside { json!(keys) } else { json!([]) } })
    }
}

/// Compares without giving away how much was right.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |x, (a, b)| x | (a ^ b)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn only_the_owner_gets_in() {
        let f = std::env::temp_dir().join(format!("vav-login-{}.json", random_id()));
        let l = Login::open(f.clone()).unwrap();
        let code = l.code().unwrap();
        assert!(l.set_up("WRONG", "long enough words").await.is_err());
        assert!(l.set_up(&code, "short").await.is_err());
        let s = l.set_up(&code, "long enough words").await.unwrap();
        assert!(l.is_in(Some(&s)) && !l.is_in(Some("x")) && !l.is_in(None));
        assert!(l.set_up(&code, "someone else here").await.is_err());
        // A restart keeps the password and forgets who was in.
        let l = Login::open(f.clone()).unwrap();
        assert!(l.code().is_none() && !l.is_in(Some(&s)));
        assert!(l.enter("wrong words here").await.is_err());
        let Next::In(s) = l.enter("long enough words").await.unwrap() else { panic!() };
        let Next::In(other) = l.enter("long enough words").await.unwrap() else { panic!() };
        l.new_password("long enough words", "a different one", Some(&s)).await.unwrap();
        assert!(l.is_in(Some(&s)) && !l.is_in(Some(&other)));
        assert!(l.enter("long enough words").await.is_err());
        l.leave(Some(&s));
        assert!(!l.is_in(Some(&s)));
        assert!(webauthn("http://192.168.1.5:8570").is_err() && webauthn("http://films.example.com").is_err());
        assert!(webauthn("https://films.example.com").is_ok() && webauthn("http://localhost:8570").is_ok());
        std::fs::remove_file(f).unwrap();
    }
}
