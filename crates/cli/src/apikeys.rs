//! `merlit apikeys status|set|clear`: the API keys of outside services, kept out of the
//! repository (ADR 0005). The machine settings file is tracked in git (ADR 0002), so a key lives in
//! the OS keyring (Windows Credential Manager, macOS Keychain, Linux keyutils), or in an
//! environment variable for CI or a one-off run.
//!
//! Known keys (name: label, environment variable):
//!
//! ```text
//! openalex   OpenAlex API key                 OPENALEX_API_KEY
//! crossref   Crossref Metadata Plus API key   CROSSREF_PLUS_TOKEN
//! ```
//!
//! A key is looked up in this order: its environment variable (trimmed; it wins), then this tool's
//! keyring entry (service `merlit-<name>`, user `api_key`), then the entry the Python tools
//! wrote (`tools/base/apikeys.py` through the `keyring` package: service `<name>`, user `api_key`),
//! so a key stored before the move to Rust is still found. `set` writes only this tool's entry;
//! `clear` removes both entries, so a cleared key is gone. On Windows the Python entry is a generic
//! credential whose target is `<name>` (when its user name is `api_key`), else `api_key@<name>`,
//! with a UTF-16 (else UTF-8) blob; this tool's entry has the target `merlit-<name>` and the
//! user name `api_key`, so the Python tools read it as `keyring.get_password("merlit-<name>",
//! "api_key")`. On macOS both are generic passwords (service, account). On Linux this tool uses
//! keyutils, where the Python Secret Service entry is not visible, and keyutils does not survive a
//! reboot: on Linux prefer the environment variable (`set` says so).
//!
//! No output, message or error holds a key value. A debug build (the tests' binary) reads and
//! writes the JSON file named by `MERLIT_TEST_KEYRING` instead of the OS keyring, so tests
//! never touch it; a release build ignores the variable.

use std::path::PathBuf;
use std::sync::Arc;

use crate::pyjson::Value;

/// One known key.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KeySpec {
    pub name: &'static str,
    pub label: &'static str,
    pub env: &'static str,
}

pub const KEYS: [KeySpec; 2] = [
    KeySpec { name: "openalex", label: "OpenAlex API key", env: "OPENALEX_API_KEY" },
    KeySpec { name: "crossref", label: "Crossref Metadata Plus API key", env: "CROSSREF_PLUS_TOKEN" },
];

/// The Mistral API key of `merlit ocr`. Not one of [`KEYS`]: `status`, `set` and `clear` do not
/// manage it. It is read as the former `tools/ocr/mistralkey.py` read it ([`Keys::mistral`]): the
/// `MISTRAL_API_KEY` environment variable (trimmed; it wins), else the python-keyring entry
/// (service `mistral`, user `api_key`), stored with `python -m keyring set mistral api_key`.
pub const MISTRAL: KeySpec = KeySpec { name: "mistral", label: "Mistral API key", env: "MISTRAL_API_KEY" };

/// The keyring user name of every entry (this tool's and the Python tools').
pub const USERNAME: &str = "api_key";
/// This tool's keyring service is this prefix and the key's name.
pub const OWN_PREFIX: &str = "merlit-";
/// What a key value is replaced by in a message.
pub const MASK: &str = "***";
/// Debug builds only: a JSON file that stands in for the OS keyring (tests).
pub const TEST_KEYRING_ENV: &str = "MERLIT_TEST_KEYRING";

/// The spec of a known key name.
pub fn spec(name: &str) -> Result<&'static KeySpec, String> {
    KEYS.iter().find(|k| k.name == name).ok_or_else(|| {
        let names: Vec<&str> = KEYS.iter().map(|k| k.name).collect();
        format!("unknown API key '{name}': expected one of {}", names.join(", "))
    })
}

/// Where the keys are kept. Reads that fail are treated as absent by `Keys`; an Err text names the
/// failure, never a value.
pub trait Vault: Send + Sync {
    /// This tool's entry.
    fn read_own(&self, spec: &KeySpec) -> Result<Option<String>, String>;
    /// The entry the Python tools wrote.
    fn read_legacy(&self, spec: &KeySpec) -> Result<Option<String>, String>;
    /// Write this tool's entry (never the Python one).
    fn write_own(&self, spec: &KeySpec, value: &str) -> Result<(), String>;
    /// Remove both entries; no error when there is none.
    fn delete(&self, spec: &KeySpec) -> Result<(), String>;
}

/// The OS keyring, through the `keyring` crate. The service names are `<own prefix><name>` and
/// `<legacy prefix><name>`; tests give prefixes of their own so that they never touch real keys.
pub struct OsKeyring {
    own_prefix: String,
    legacy_prefix: String,
}

impl Default for OsKeyring {
    fn default() -> OsKeyring {
        OsKeyring { own_prefix: OWN_PREFIX.into(), legacy_prefix: String::new() }
    }
}

/// The variant of a keyring error: what a message may say (an error can carry the secret's bytes).
fn kind(e: &keyring::Error) -> &'static str {
    match e {
        keyring::Error::PlatformFailure(_) => "PlatformFailure",
        keyring::Error::NoStorageAccess(_) => "NoStorageAccess",
        keyring::Error::NoEntry => "NoEntry",
        keyring::Error::BadEncoding(_) => "BadEncoding",
        keyring::Error::TooLong(..) => "TooLong",
        keyring::Error::Invalid(..) => "Invalid",
        keyring::Error::Ambiguous(_) => "Ambiguous",
        _ => "Error",
    }
}

/// A stored blob as python-keyring's Windows backend decodes it: UTF-16, else UTF-8.
#[cfg_attr(not(windows), allow(dead_code))]
fn decode_blob(blob: &[u8]) -> Option<String> {
    let utf16 = if blob.len().is_multiple_of(2) {
        let units: Vec<u16> = blob.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
        let units = units.strip_prefix(&[0xFEFF]).unwrap_or(&units);
        String::from_utf16(units).ok()
    } else {
        None
    };
    utf16.or_else(|| String::from_utf8(blob.to_vec()).ok())
}

fn absent_on_no_entry<T>(r: keyring::Result<T>) -> Result<Option<T>, String> {
    match r {
        Ok(v) => Ok(Some(v)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(kind(&e).to_string()),
    }
}

impl OsKeyring {
    pub fn new() -> OsKeyring {
        OsKeyring::default()
    }

    /// An OS keyring whose entries are named with other prefixes (tests).
    pub fn with_prefixes(own_prefix: &str, legacy_prefix: &str) -> OsKeyring {
        OsKeyring { own_prefix: own_prefix.into(), legacy_prefix: legacy_prefix.into() }
    }

    fn own_entry(&self, spec: &KeySpec) -> Result<keyring::Entry, String> {
        let service = format!("{}{}", self.own_prefix, spec.name);
        // On Windows the target is the service itself, so python-keyring reads it as (service, user).
        #[cfg(windows)]
        let entry = keyring::Entry::new_with_target(&service, &service, USERNAME);
        #[cfg(not(windows))]
        let entry = keyring::Entry::new(&service, USERNAME);
        entry.map_err(|e| kind(&e).to_string())
    }

    fn legacy_service(&self, spec: &KeySpec) -> String {
        format!("{}{}", self.legacy_prefix, spec.name)
    }

    /// python-keyring's Windows targets of (service, api_key): the service when its user name is
    /// `api_key`, then `api_key@service` (its "compound" name).
    #[cfg(windows)]
    fn legacy_targets(&self, spec: &KeySpec) -> Result<Vec<keyring::Entry>, String> {
        let service = self.legacy_service(spec);
        [service.clone(), format!("{USERNAME}@{service}")]
            .iter()
            .map(|t| keyring::Entry::new_with_target(t, &service, USERNAME).map_err(|e| kind(&e).to_string()))
            .collect()
    }

    #[cfg(windows)]
    fn user_of(entry: &keyring::Entry) -> Result<Option<String>, String> {
        Ok(absent_on_no_entry(entry.get_attributes())?.map(|a| a.get("username").cloned().unwrap_or_default()))
    }
}

impl Vault for OsKeyring {
    fn read_own(&self, spec: &KeySpec) -> Result<Option<String>, String> {
        absent_on_no_entry(self.own_entry(spec)?.get_password())
    }

    #[cfg(windows)]
    fn read_legacy(&self, spec: &KeySpec) -> Result<Option<String>, String> {
        let targets = self.legacy_targets(spec)?;
        let (direct, compound) = (&targets[0], &targets[1]);
        if Self::user_of(direct)?.as_deref() == Some(USERNAME) {
            return Ok(absent_on_no_entry(direct.get_secret())?.and_then(|b| decode_blob(&b)));
        }
        Ok(absent_on_no_entry(compound.get_secret())?.and_then(|b| decode_blob(&b)))
    }

    #[cfg(target_os = "macos")]
    fn read_legacy(&self, spec: &KeySpec) -> Result<Option<String>, String> {
        let entry = keyring::Entry::new(&self.legacy_service(spec), USERNAME).map_err(|e| kind(&e).to_string())?;
        absent_on_no_entry(entry.get_password())
    }

    /// Elsewhere the Python tools used a store this build does not read (Secret Service).
    #[cfg(not(any(windows, target_os = "macos")))]
    fn read_legacy(&self, _spec: &KeySpec) -> Result<Option<String>, String> {
        Ok(None)
    }

    fn write_own(&self, spec: &KeySpec, value: &str) -> Result<(), String> {
        self.own_entry(spec)?.set_password(value).map_err(|e| kind(&e).to_string())
    }

    fn delete(&self, spec: &KeySpec) -> Result<(), String> {
        absent_on_no_entry(self.own_entry(spec)?.delete_credential())?;
        #[cfg(windows)]
        for entry in self.legacy_targets(spec)? {
            // python-keyring deletes a target only when its user name is `api_key`
            if Self::user_of(&entry)?.as_deref() == Some(USERNAME) {
                absent_on_no_entry(entry.delete_credential())?;
            }
        }
        #[cfg(target_os = "macos")]
        {
            let entry = keyring::Entry::new(&self.legacy_service(spec), USERNAME).map_err(|e| kind(&e).to_string())?;
            absent_on_no_entry(entry.delete_credential())?;
        }
        Ok(())
    }
}

/// A JSON file standing in for the keyring: `{"own": {name: value}, "legacy": {name: value}}`.
/// For tests only (the Dashboard's, and the debug binary's through `MERLIT_TEST_KEYRING`).
pub struct FileVault {
    path: PathBuf,
}

impl FileVault {
    pub fn new(path: impl Into<PathBuf>) -> FileVault {
        FileVault { path: path.into() }
    }

    fn load(&self) -> Result<serde_json::Value, String> {
        match std::fs::read_to_string(&self.path) {
            Ok(t) => serde_json::from_str(&t).map_err(|e| format!("bad test keyring: {e}")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(serde_json::json!({})),
            Err(e) => Err(e.to_string()),
        }
    }

    fn save(&self, v: &serde_json::Value) -> Result<(), String> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        std::fs::write(&self.path, v.to_string()).map_err(|e| e.to_string())
    }

    fn read(&self, side: &str, spec: &KeySpec) -> Result<Option<String>, String> {
        Ok(self.load()?[side][spec.name].as_str().map(str::to_string))
    }

    /// Put a value in the stand-in of the Python entry (tests of the read-old path).
    pub fn write_legacy(&self, spec: &KeySpec, value: &str) -> Result<(), String> {
        let mut v = self.load()?;
        v["legacy"][spec.name] = serde_json::Value::String(value.into());
        self.save(&v)
    }
}

impl Vault for FileVault {
    fn read_own(&self, spec: &KeySpec) -> Result<Option<String>, String> {
        self.read("own", spec)
    }
    fn read_legacy(&self, spec: &KeySpec) -> Result<Option<String>, String> {
        self.read("legacy", spec)
    }
    fn write_own(&self, spec: &KeySpec, value: &str) -> Result<(), String> {
        let mut v = self.load()?;
        v["own"][spec.name] = serde_json::Value::String(value.into());
        self.save(&v)
    }
    fn delete(&self, spec: &KeySpec) -> Result<(), String> {
        let mut v = self.load()?;
        for side in ["own", "legacy"] {
            if let Some(m) = v.get_mut(side).and_then(serde_json::Value::as_object_mut) {
                m.remove(spec.name);
            }
        }
        self.save(&v)
    }
}

/// An environment lookup (the process environment, or a test's own).
pub type EnvFn = dyn Fn(&str) -> Option<String> + Send + Sync;

/// The keys of this machine: a vault and an environment. Cheap to clone.
#[derive(Clone)]
pub struct Keys {
    vault: Arc<dyn Vault>,
    env: Arc<EnvFn>,
}

/// Python's `str.strip()`.
fn strip(s: &str) -> &str {
    merlit_core::pytext::strip(s)
}

impl Keys {
    pub fn new(vault: Arc<dyn Vault>, env: Arc<EnvFn>) -> Keys {
        Keys { vault, env }
    }

    /// The process environment and the OS keyring (in a debug build, the file named by
    /// `MERLIT_TEST_KEYRING` when it is set).
    pub fn system() -> Keys {
        let test_file = if cfg!(debug_assertions) { std::env::var_os(TEST_KEYRING_ENV) } else { None };
        let vault: Arc<dyn Vault> = match test_file {
            Some(p) if !p.is_empty() => Arc::new(FileVault::new(p)),
            _ => Arc::new(OsKeyring::new()),
        };
        Keys { vault, env: Arc::new(|name| std::env::var(name).ok()) }
    }

    /// An environment variable, as this machine's lookup sees it.
    pub fn var(&self, name: &str) -> Option<String> {
        (self.env)(name)
    }

    /// (value, source) of a key: source "env" or "keyring", or None with "" when it is not set.
    pub fn lookup(&self, name: &str) -> Result<(String, Option<&'static str>), String> {
        let spec = spec(name)?;
        let env = self.var(spec.env).unwrap_or_default();
        if !strip(&env).is_empty() {
            return Ok((strip(&env).to_string(), Some("env")));
        }
        // A keyring that cannot be read (locked, no backend) counts as absent.
        let mut value = self.vault.read_own(spec).ok().flatten().unwrap_or_default();
        if strip(&value).is_empty() {
            value = self.vault.read_legacy(spec).ok().flatten().unwrap_or_default();
        }
        if strip(&value).is_empty() {
            return Ok((String::new(), None));
        }
        Ok((strip(&value).to_string(), Some("keyring")))
    }

    /// The Mistral API key, or "" when it is not set: [`MISTRAL`]'s environment variable, else its
    /// python-keyring entry; a keyring that cannot be read counts as absent (mistralkey.py).
    pub fn mistral(&self) -> String {
        let env = self.var(MISTRAL.env).unwrap_or_default();
        if !strip(&env).is_empty() {
            return strip(&env).to_string();
        }
        strip(&self.vault.read_legacy(&MISTRAL).ok().flatten().unwrap_or_default()).to_string()
    }

    /// The key, or "" when it is not set (or not known).
    pub fn get(&self, name: &str) -> String {
        self.lookup(name).map(|(v, _)| v).unwrap_or_default()
    }

    /// `{"label", "env", "set", "source"}` of one key; never its value.
    pub fn status_of(&self, name: &str) -> Result<Value, String> {
        let spec = spec(name)?;
        let (value, source) = self.lookup(name)?;
        Ok(Value::obj([
            ("label", Value::str(spec.label)),
            ("env", Value::str(spec.env)),
            ("set", Value::Bool(!value.is_empty())),
            ("source", Value::opt(source)),
        ]))
    }

    /// `{name: status_of(name)}` for every known key.
    pub fn status(&self) -> Value {
        Value::Obj(KEYS.iter().map(|k| (k.name.to_string(), self.status_of(k.name).expect("a known key"))).collect())
    }

    /// The `status` text: one line per key, `name label set (source)` or `not set`.
    pub fn status_text(&self) -> String {
        KEYS.iter()
            .map(|k| {
                let (value, source) = self.lookup(k.name).unwrap_or_default();
                let place =
                    if value.is_empty() { "not set".to_string() } else { format!("set ({})", source.unwrap_or("")) };
                format!("{:<10} {:<32} {place}\n", k.name, k.label)
            })
            .collect()
    }

    /// Store a key in this tool's keyring entry (trimmed; it may not be empty or hold white space).
    pub fn store(&self, name: &str, value: &str) -> Result<(), String> {
        let spec = spec(name)?;
        let value = strip(value);
        if value.is_empty() {
            return Err(format!("empty value for {}", spec.label));
        }
        if value.chars().any(merlit_core::pytext::is_space) {
            return Err(format!("{} must not contain white space", spec.label));
        }
        self.vault.write_own(spec, value).map_err(|e| format!("cannot store {} in the OS keyring: {e}", spec.label))
    }

    /// Remove a key from the keyring, this tool's entry and the Python one (no error when absent).
    pub fn clear(&self, name: &str) -> Result<(), String> {
        let spec = spec(name)?;
        self.vault.delete(spec).map_err(|e| format!("cannot remove {} from the OS keyring: {e}", spec.label))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    /// The fake keyring of test_apikeys.py: a map, or a keyring that fails every call.
    #[derive(Default)]
    pub(crate) struct Memory {
        pub own: Mutex<HashMap<String, String>>,
        pub legacy: Mutex<HashMap<String, String>>,
        pub fail: bool,
    }

    impl Vault for Memory {
        fn read_own(&self, spec: &KeySpec) -> Result<Option<String>, String> {
            if self.fail {
                return Err("locked".into());
            }
            Ok(self.own.lock().unwrap().get(spec.name).cloned())
        }
        fn read_legacy(&self, spec: &KeySpec) -> Result<Option<String>, String> {
            if self.fail {
                return Err("locked".into());
            }
            Ok(self.legacy.lock().unwrap().get(spec.name).cloned())
        }
        fn write_own(&self, spec: &KeySpec, value: &str) -> Result<(), String> {
            if self.fail {
                return Err("PlatformFailure".into());
            }
            self.own.lock().unwrap().insert(spec.name.into(), value.into());
            Ok(())
        }
        fn delete(&self, spec: &KeySpec) -> Result<(), String> {
            self.own.lock().unwrap().remove(spec.name);
            self.legacy.lock().unwrap().remove(spec.name);
            Ok(())
        }
    }

    fn keys_with(vault: Arc<Memory>, env: &[(&str, &str)]) -> Keys {
        let env: HashMap<String, String> = env.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        Keys::new(vault, Arc::new(move |n| env.get(n).cloned()))
    }

    /// mistralkey.py: MISTRAL_API_KEY (trimmed) wins, else the python-keyring entry `mistral`;
    /// never this tool's own entry; a failing keyring is absent.
    // scenario: external-services/Mistral key is read, not managed
    #[test]
    fn the_mistral_key_is_read_as_mistralkey_py_did() {
        let m = Arc::new(Memory::default());
        m.legacy.lock().unwrap().insert("mistral".into(), " from-python ".into());
        m.own.lock().unwrap().insert("mistral".into(), "never-read".into());
        assert_eq!(keys_with(m.clone(), &[("MISTRAL_API_KEY", "  from-env ")]).mistral(), "from-env");
        assert_eq!(keys_with(m.clone(), &[("MISTRAL_API_KEY", "  ")]).mistral(), "from-python");
        m.legacy.lock().unwrap().clear();
        assert_eq!(keys_with(m, &[]).mistral(), "");
        let failing = Arc::new(Memory { fail: true, ..Default::default() });
        assert_eq!(keys_with(failing, &[]).mistral(), "");
    }

    // scenario: external-services/Environment wins over the keyring
    #[test]
    fn env_wins_over_keyring() {
        let m = Arc::new(Memory::default());
        m.own.lock().unwrap().insert("openalex".into(), "from-keyring".into());
        let k = keys_with(m, &[("OPENALEX_API_KEY", "  from-env ")]);
        assert_eq!(k.lookup("openalex").unwrap(), ("from-env".to_string(), Some("env")));
    }

    #[test]
    fn keyring_fallback_and_absent() {
        let m = Arc::new(Memory::default());
        m.own.lock().unwrap().insert("crossref".into(), "tok".into());
        let k = keys_with(m, &[]);
        assert_eq!(k.lookup("crossref").unwrap(), ("tok".to_string(), Some("keyring")));
        assert_eq!(k.lookup("openalex").unwrap(), (String::new(), None));
    }

    // scenario: external-services/A key stored by the old tools is still found
    #[test]
    fn own_entry_first_then_the_python_one() {
        let m = Arc::new(Memory::default());
        m.legacy.lock().unwrap().insert("openalex".into(), " old ".into());
        let k = keys_with(m.clone(), &[]);
        assert_eq!(k.lookup("openalex").unwrap(), ("old".to_string(), Some("keyring")));
        m.own.lock().unwrap().insert("openalex".into(), "new".into());
        assert_eq!(k.get("openalex"), "new");
    }

    // scenario: external-services/Status never holds a value
    #[test]
    fn missing_or_failing_keyring_is_absent() {
        let k = keys_with(Arc::new(Memory { fail: true, ..Default::default() }), &[]);
        assert_eq!(k.get("openalex"), "");
        assert_eq!(k.get("nope"), "");
    }

    #[test]
    fn a_failing_store_names_the_error_kind_only() {
        let k = keys_with(Arc::new(Memory { fail: true, ..Default::default() }), &[]);
        let e = k.store("openalex", "abc").unwrap_err();
        assert_eq!(e, "cannot store OpenAlex API key in the OS keyring: PlatformFailure");
    }

    // scenario: external-services/Status never holds a value
    #[test]
    fn status_never_holds_a_value() {
        let m = Arc::new(Memory::default());
        m.own.lock().unwrap().insert("openalex".into(), "secret-value-123".into());
        let st = keys_with(m, &[]).status();
        assert_eq!(
            st.dumps(),
            r#"{"openalex": {"label": "OpenAlex API key", "env": "OPENALEX_API_KEY", "set": true, "source": "keyring"}, "crossref": {"label": "Crossref Metadata Plus API key", "env": "CROSSREF_PLUS_TOKEN", "set": false, "source": null}}"#
        );
    }

    #[test]
    fn status_text_is_the_scripts() {
        let m = Arc::new(Memory::default());
        m.own.lock().unwrap().insert("crossref".into(), "k".into());
        let k = keys_with(m, &[("OPENALEX_API_KEY", "x")]);
        assert_eq!(
            k.status_text(),
            "openalex   OpenAlex API key                 set (env)\ncrossref   Crossref Metadata Plus API key   set (keyring)\n"
        );
    }

    // scenario: external-services/Set writes only this tool's entry
    // scenario: external-services/Clear removes both entries
    #[test]
    fn store_writes_only_the_own_entry_and_clear_removes_both() {
        let m = Arc::new(Memory::default());
        m.legacy.lock().unwrap().insert("openalex".into(), "old".into());
        let k = keys_with(m.clone(), &[]);
        k.store("openalex", " abc \n").unwrap();
        assert_eq!(m.own.lock().unwrap().get("openalex").map(String::as_str), Some("abc"));
        assert_eq!(m.legacy.lock().unwrap().get("openalex").map(String::as_str), Some("old"));
        k.clear("openalex").unwrap();
        assert!(m.own.lock().unwrap().is_empty() && m.legacy.lock().unwrap().is_empty());
        k.clear("openalex").unwrap(); // clearing an absent key is fine
    }

    // scenario: external-services/Bad values are refused
    #[test]
    fn store_refuses() {
        let k = keys_with(Arc::new(Memory::default()), &[]);
        for (name, value, want) in
            [("nope", "x", "unknown"), ("openalex", "  ", "empty"), ("openalex", "a b", "white space")]
        {
            let e = k.store(name, value).unwrap_err();
            assert!(e.contains(want), "{e}");
        }
        assert_eq!(spec("nope").unwrap_err(), "unknown API key 'nope': expected one of openalex, crossref");
    }

    #[test]
    fn python_blobs_decode_as_utf16_then_utf8() {
        let utf16: Vec<u8> = "kéy".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(decode_blob(&utf16).as_deref(), Some("kéy"));
        assert_eq!(decode_blob(b"abc").as_deref(), Some("abc"));
    }

    #[test]
    fn the_file_vault_keeps_both_sides() {
        let dir = std::env::temp_dir().join(format!("merlit-filevault-{}", std::process::id()));
        let v = FileVault::new(dir.join("k.json"));
        let spec = spec("crossref").unwrap();
        v.write_legacy(spec, "old").unwrap();
        assert_eq!(v.read_legacy(spec).unwrap().as_deref(), Some("old"));
        v.write_own(spec, "new").unwrap();
        assert_eq!(v.read_own(spec).unwrap().as_deref(), Some("new"));
        v.delete(spec).unwrap();
        assert_eq!((v.read_own(spec).unwrap(), v.read_legacy(spec).unwrap()), (None, None));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The real Windows Credential Manager, under service names no real key uses: the entry this
    /// tool writes, and an entry laid out as python-keyring writes it (target = service, user
    /// `api_key`, UTF-16 blob; or the compound target `api_key@service`).
    #[cfg(windows)]
    #[test]
    fn os_keyring_reads_the_python_layout_and_writes_its_own() {
        let pid = std::process::id();
        let own = format!("merlit-test-{pid}-");
        let legacy = format!("merlit-legacytest-{pid}-");
        let kr = OsKeyring::with_prefixes(&own, &legacy);
        let openalex = spec("openalex").unwrap();
        let crossref = spec("crossref").unwrap();
        let python_entry = |target: &str, user: &str, value: &str| {
            let service = format!("{legacy}{}", openalex.name);
            let e = keyring::Entry::new_with_target(target, &service, user).unwrap();
            e.set_password(value).unwrap(); // UTF-16, as python-keyring's CredWrite stores a str
            e
        };
        let direct_target = format!("{legacy}openalex");
        let compound_target = format!("api_key@{legacy}openalex");
        // nothing stored yet
        assert_eq!(kr.read_own(openalex).unwrap(), None);
        assert_eq!(kr.read_legacy(openalex).unwrap(), None);
        // python's direct target
        let direct = python_entry(&direct_target, USERNAME, "fake-python-key");
        assert_eq!(kr.read_legacy(openalex).unwrap().as_deref(), Some("fake-python-key"));
        // a direct target of another user is skipped for the compound one
        direct.delete_credential().unwrap();
        let other = python_entry(&direct_target, "someone", "not-ours");
        let compound = python_entry(&compound_target, USERNAME, "fake-compound-key");
        assert_eq!(kr.read_legacy(openalex).unwrap().as_deref(), Some("fake-compound-key"));
        // this tool's entry: written, read back first, and readable as python reads (service, user)
        let keys = Keys::new(Arc::new(OsKeyring::with_prefixes(&own, &legacy)), Arc::new(|_| None));
        assert_eq!(keys.lookup("openalex").unwrap(), ("fake-compound-key".to_string(), Some("keyring")));
        keys.store("openalex", "fake-rust-key").unwrap();
        assert_eq!(keys.lookup("openalex").unwrap(), ("fake-rust-key".to_string(), Some("keyring")));
        let own_target = format!("{own}openalex");
        let as_python = keyring::Entry::new_with_target(&own_target, &own_target, USERNAME).unwrap();
        assert_eq!(as_python.get_attributes().unwrap()["username"], USERNAME);
        assert_eq!(decode_blob(&as_python.get_secret().unwrap()).as_deref(), Some("fake-rust-key"));
        assert_eq!(kr.read_own(crossref).unwrap(), None);
        // clear removes this tool's entry and python's `api_key` entries, not another user's
        keys.clear("openalex").unwrap();
        assert_eq!(keys.lookup("openalex").unwrap(), (String::new(), None));
        assert!(matches!(compound.get_password(), Err(keyring::Error::NoEntry)));
        assert_eq!(other.get_password().unwrap(), "not-ours");
        other.delete_credential().unwrap();
        keys.clear("openalex").unwrap();
    }
}
