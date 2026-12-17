//! The set-up of the Word pane on Windows itself: the user's certificate store, the registry, the key file and
//! the process of the service.
//!
//! The real store and the real registry keys are out of reach of a debug build and of anything that cargo starts
//! ([`refusal`]): the tests use an in-memory store and a key of their own.

use std::ffi::c_void;
use std::fs::{File, TryLockError};
use std::io::Write;
use std::os::windows::io::FromRawHandle;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use windows::core::{Error, HSTRING, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, LocalFree, ERROR_CANCELLED, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, GENERIC_WRITE, HANDLE, HLOCAL,
    WIN32_ERROR,
};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
};
use windows::Win32::Security::Cryptography::{
    CertAddEncodedCertificateToStore, CertCloseStore, CertCreateCertificateContext, CertDeleteCertificateFromStore,
    CertFindCertificateInStore, CertFreeCertificateContext, CertGetCertificateContextProperty, CertOpenStore,
    CERT_CONTEXT, CERT_FIND_SHA1_HASH, CERT_OPEN_STORE_FLAGS, CERT_SHA1_HASH_PROP_ID, CERT_STORE_ADD_NEW,
    CERT_STORE_PROV_SYSTEM_W, CERT_SYSTEM_STORE_CURRENT_USER, CRYPT_INTEGER_BLOB, HCERTSTORE, X509_ASN_ENCODING,
};
use windows::Win32::Security::{
    GetTokenInformation, TokenUser, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
};
use windows::Win32::Storage::FileSystem::{CreateFileW, CREATE_NEW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_NONE};
use windows::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use super::setup::{unfinished, Holder, System, Unconfirmed, Value};
use super::{manifest, Address};

/// Where Word looks for the add-ins of the user.
const DEVELOPER: &str = r"Software\Microsoft\Office\16.0\WEF\Developer";
/// What Windows starts when the user signs in.
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Our value in [`RUN`].
const RUN_VALUE: &str = "MerlitWord";
/// How long to wait for an answer to the question of Windows about the certificate.
const ANSWER: Duration = Duration::from_secs(120);
/// How long the service may take to answer after its start.
const START: Duration = Duration::from_secs(30);
/// Held while the Word pane is turned on or off, and for as long as a question of Windows is open.
const LOCK_FILE: &str = "word-setup.lock";

/// Err when this process may not touch the account's own certificates, add-ins and sign-in programs.
pub fn refusal() -> Result<(), String> {
    match cfg!(debug_assertions) || cfg!(test) || std::env::var_os("CARGO_MANIFEST_DIR").is_some() {
        true => Err("a debug build, or a program that cargo started, does not touch the certificates and the registry of the account; use an installed Merlit".into()),
        false => Ok(()),
    }
}

/// The account of the user.
pub struct Windows {
    developer: String,
    run: String,
    address: Address,
    lock: Option<Arc<File>>,
}

impl Windows {
    /// `change`: keep every other process of Merlit from changing the set-up at the same time.
    pub fn new(change: bool) -> Result<Windows, String> {
        refusal()?;
        let lock = if change { Some(Arc::new(lock(&crate::dataroot::state_dir()?)?)) } else { None };
        Ok(Windows { developer: DEVELOPER.into(), run: RUN.into(), address: Address::default(), lock })
    }

    /// The key and the name of a registry value.
    fn entry(&self, value: Value) -> Result<(&str, &str), String> {
        let (key, name) = match value {
            Value::AddIn => (self.developer.as_str(), manifest::ID),
            Value::SignIn => (self.run.as_str(), RUN_VALUE),
        };
        if [DEVELOPER, RUN].contains(&key) {
            refusal()?;
        }
        Ok((key, name))
    }

    /// Change the certificates on a thread of its own: Windows asks the user, and the call returns only with the
    /// answer. The thread keeps the lock, so that nothing else is changed while the question is open.
    fn ask(&self, der: &[u8], change: fn(&Store, &[u8]) -> Result<(), Unconfirmed>) -> Result<(), Unconfirmed> {
        let (der, lock) = (der.to_vec(), self.lock.clone());
        within(ANSWER, move || {
            let done = Store::root().map_err(Unconfirmed::Failed).and_then(|store| change(&store, &der));
            drop(lock);
            done
        })
    }
}

fn lock(dir: &Path) -> Result<File, String> {
    let path = dir.join(LOCK_FILE);
    let failed = |e: std::io::Error| format!("cannot lock {}: {e}", path.display());
    std::fs::create_dir_all(dir).map_err(failed)?;
    let file = File::options().create(true).truncate(false).write(true).open(&path).map_err(failed)?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => {
            Err("the Word pane is being turned on or off already; if a window of Windows asks about a certificate, answer it, then try again".into())
        }
        Err(TryLockError::Error(e)) => Err(failed(e)),
    }
}

/// The result of `work`, when it comes in time; it goes on otherwise.
fn within(limit: Duration, work: impl FnOnce() -> Result<(), Unconfirmed> + Send + 'static) -> Result<(), Unconfirmed> {
    let (send, answer) = mpsc::channel();
    std::thread::spawn(move || send.send(work()));
    match answer.recv_timeout(limit) {
        Ok(done) => done,
        Err(mpsc::RecvTimeoutError::Timeout) => Err(Unconfirmed::NoAnswer),
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            Err(Unconfirmed::Failed("the change of the certificates ended early".into()))
        }
    }
}

impl System for Windows {
    fn trusted(&self, der: &[u8]) -> Result<bool, String> {
        Ok(Store::root()?.find(der)?.is_some())
    }

    fn trust(&self, der: &[u8]) -> Result<(), Unconfirmed> {
        self.ask(der, Store::add)
    }

    fn untrust(&self, der: &[u8]) -> Result<(), Unconfirmed> {
        self.ask(der, Store::remove)
    }

    fn value(&self, value: Value) -> Result<Option<String>, String> {
        let (key, name) = self.entry(value)?;
        read_value(key, name)
    }

    fn set_value(&self, value: Value, text: Option<&str>) -> Result<(), String> {
        let (key, name) = self.entry(value)?;
        write_value(key, name, text)
    }

    fn write(&self, path: &Path, text: &[u8], private: bool) -> Result<(), String> {
        let new = unfinished(path);
        let written = || -> std::io::Result<()> {
            let mut file = if private { create_private(&new)? } else { File::create(&new)? };
            file.write_all(text)?;
            file.sync_all()?;
            drop(file);
            // the access list goes with the file
            std::fs::rename(&new, path)
        };
        written().map_err(|e| {
            let _ = std::fs::remove_file(&new);
            format!("cannot write {}: {e}", path.display())
        })
    }

    fn holder(&self, certs: &[PathBuf], programs: &[PathBuf]) -> Holder {
        holder(&self.address, certs, programs)
    }

    fn start(&self, exe: &Path, cert: &Path) -> Result<(), String> {
        let mut command = Command::new(exe);
        command.args(["word", "serve"]);
        start(command, &self.address, cert)
    }

    fn stop(&self, pid: u32, exe: &Path) -> Result<(), String> {
        stop(pid, exe)
    }
}

/// Do two paths name the same program? Also when one of them goes through a link or a short name.
fn same(a: &Path, b: &Path) -> bool {
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()).to_string_lossy().to_lowercase();
    real(a) == real(b)
}

/// Who listens on the port of this address; see [`System::holder`].
pub fn holder(address: &Address, certs: &[PathBuf], programs: &[PathBuf]) -> Holder {
    let Some((pid, exe)) = super::port_holder(address.port) else { return Holder::Nobody };
    let merlit = exe.as_ref().is_some_and(|exe| programs.iter().any(|p| same(p, exe)));
    match exe {
        Some(exe) if merlit && certs.iter().any(|c| super::identifies(address, c)) => Holder::Service { pid, exe },
        _ => Holder::Other {
            name: super::port_program(address.port).unwrap_or_else(|| format!("process {pid}")),
            merlit,
        },
    }
}

/// Start the service with this command, without a window and to go on after this process; Ok when it answers.
pub fn start(mut command: Command, address: &Address, cert: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::Foundation::{SetHandleInformation, HANDLE_FLAG_INHERIT};
    use windows_sys::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE};
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    // else a program that reads our output through a pipe would wait for the end of the service
    for id in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        // SAFETY: the handles are this process's own; one that is not there makes the call fail, with no effect.
        unsafe { SetHandleInformation(GetStdHandle(id), HANDLE_FLAG_INHERIT, 0) };
    }
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let flags = CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW;
    // a job that forbids the breakaway refuses the first start
    let started = command
        .creation_flags(flags | CREATE_BREAKAWAY_FROM_JOB)
        .spawn()
        .or_else(|_| command.creation_flags(flags).spawn());
    let mut child = started.map_err(|e| format!("cannot start the Word service: {e}"))?;
    let deadline = Instant::now() + START;
    loop {
        // asked before the service: one that ended may have found another service of ours there
        let ended = !matches!(child.try_wait(), Ok(None));
        if super::answers(address, cert) {
            return Ok(());
        }
        if ended {
            return Err("the Word service ended at once; `merlit word serve` says why".into());
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err("the Word service does not answer".into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// End this process, if it still runs this program, and wait for its end.
pub fn stop(pid: u32, exe: &Path) -> Result<(), String> {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, TerminateProcess, WaitForSingleObject, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
        PROCESS_TERMINATE,
    };
    let failed = |why: String| Err(format!("cannot stop the Word service (process {pid}): {why}"));
    // SAFETY: the handle is checked before its use and closed once.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, 0, pid);
        if process.is_null() {
            return failed(std::io::Error::last_os_error().to_string());
        }
        let done = if super::program_path(process).is_some_and(|path| same(&path, exe)) {
            TerminateProcess(process, 0);
            // one that was ending already refuses, and ends
            match WaitForSingleObject(process, 10_000) {
                WAIT_OBJECT_0 => Ok(()),
                _ => failed("it does not end".into()),
            }
        } else {
            failed("another program has its number now".into())
        };
        CloseHandle(process);
        done
    }
}

fn read_value(key: &str, name: &str) -> Result<Option<String>, String> {
    let mut text = vec![0u16; 32 * 1024]; // the longest path of Windows
    let mut size = (text.len() * 2) as u32;
    // SAFETY: `size` is the size of `text`, and both outlive the call.
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(key),
            &HSTRING::from(name),
            RRF_RT_REG_SZ,
            None,
            Some(text.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    match read {
        ERROR_SUCCESS => Ok(Some(String::from_utf16_lossy(text.split(|&c| c == 0).next().unwrap_or_default()))),
        ERROR_FILE_NOT_FOUND => Ok(None),
        e => Err(registry_error("read", key, name, e)),
    }
}

/// Write one value and no other, or remove it; the key is made when it is not there.
fn write_value(key: &str, name: &str, text: Option<&str>) -> Result<(), String> {
    let (path, value) = (HSTRING::from(key), HSTRING::from(name));
    // SAFETY: the strings and the data outlive the calls; the size is the one of the data, its final zero included.
    let done = unsafe {
        match text {
            Some(text) => {
                let data: Vec<u16> = text.encode_utf16().chain([0]).collect();
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    &path,
                    &value,
                    REG_SZ.0,
                    Some(data.as_ptr().cast()),
                    (data.len() * 2) as u32,
                )
            }
            None => RegDeleteKeyValueW(HKEY_CURRENT_USER, &path, &value),
        }
    };
    match done {
        ERROR_SUCCESS => Ok(()),
        ERROR_FILE_NOT_FOUND if text.is_none() => Ok(()),
        e => Err(registry_error("change", key, name, e)),
    }
}

fn registry_error(what: &str, key: &str, name: &str, e: WIN32_ERROR) -> String {
    format!(r"cannot {what} the registry value HKCU\{key}\{name}: {}", Error::from(e.to_hresult()).message())
}

/// An open certificate store.
struct Store(HCERTSTORE);

impl Drop for Store {
    fn drop(&mut self) {
        // SAFETY: opened by us, closed once.
        let _ = unsafe { CertCloseStore(Some(self.0), 0) };
    }
}

/// A certificate in memory, or the one found in a store.
struct Context(*mut CERT_CONTEXT);

impl Drop for Context {
    fn drop(&mut self) {
        // SAFETY: ours to free, once.
        let _ = unsafe { CertFreeCertificateContext(Some(self.0)) };
    }
}

impl Store {
    /// The certificates that this account trusts.
    fn root() -> Result<Store, String> {
        refusal()?;
        let name = HSTRING::from("Root");
        // SAFETY: the name outlives the call.
        let opened = unsafe {
            CertOpenStore(
                CERT_STORE_PROV_SYSTEM_W,
                Default::default(),
                None,
                CERT_OPEN_STORE_FLAGS(CERT_SYSTEM_STORE_CURRENT_USER),
                Some(name.as_ptr().cast()),
            )
        };
        opened.map(Store).map_err(|e| format!("cannot open the certificates of the account: {}", e.message()))
    }

    /// The certificate with the thumbprint of this one, when it is there.
    fn find(&self, der: &[u8]) -> Result<Option<Context>, String> {
        let failed = |e: Error| format!("cannot read the certificate: {}", e.message());
        let mut thumbprint = [0u8; 20];
        let mut size = thumbprint.len() as u32;
        // SAFETY: each pointer is to a value that outlives its call, with its own size; the contexts are freed by `Context`.
        unsafe {
            let own = CertCreateCertificateContext(X509_ASN_ENCODING, der);
            if own.is_null() {
                return Err(failed(Error::from_win32()));
            }
            let own = Context(own);
            CertGetCertificateContextProperty(
                own.0,
                CERT_SHA1_HASH_PROP_ID,
                Some(thumbprint.as_mut_ptr().cast()),
                &mut size,
            )
            .map_err(failed)?;
            let hash = CRYPT_INTEGER_BLOB { cbData: size, pbData: thumbprint.as_mut_ptr() };
            let found = CertFindCertificateInStore(
                self.0,
                X509_ASN_ENCODING,
                0,
                CERT_FIND_SHA1_HASH,
                Some((&raw const hash).cast::<c_void>()),
                None,
            );
            if found.is_null() {
                return Ok(None);
            }
            let found = Context(found);
            let bytes = std::slice::from_raw_parts((*found.0).pbCertEncoded, (*found.0).cbCertEncoded as usize);
            Ok((bytes == der).then_some(found))
        }
    }

    fn add(&self, der: &[u8]) -> Result<(), Unconfirmed> {
        // SAFETY: the store is open.
        unsafe { CertAddEncodedCertificateToStore(Some(self.0), X509_ASN_ENCODING, der, CERT_STORE_ADD_NEW, None) }
            .map_err(unconfirmed)
    }

    fn remove(&self, der: &[u8]) -> Result<(), Unconfirmed> {
        let Some(found) = self.find(der).map_err(Unconfirmed::Failed)? else { return Ok(()) };
        let found = std::mem::ManuallyDrop::new(found);
        // SAFETY: the call frees the context, also when it fails.
        unsafe { CertDeleteCertificateFromStore(found.0) }.map_err(unconfirmed)
    }
}

fn unconfirmed(e: Error) -> Unconfirmed {
    match e.code() == ERROR_CANCELLED.to_hresult() {
        true => Unconfirmed::Refused,
        false => Unconfirmed::Failed(e.message()),
    }
}

/// The identifier of the user of this process, as text.
fn user() -> windows::core::Result<String> {
    // 8-byte numbers: the buffer is aligned for the structure that it gets
    let mut buffer = [0u64; 32];
    let mut size = 0;
    // SAFETY: the size is the one of the buffer, which outlives the identifier read in it; the token is closed once.
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        let read = GetTokenInformation(
            token,
            TokenUser,
            Some(buffer.as_mut_ptr().cast()),
            std::mem::size_of_val(&buffer) as u32,
            &mut size,
        );
        let _ = CloseHandle(token);
        read?;
        sid_text((*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid)
    }
}

/// # Safety
/// `sid` is a valid identifier.
unsafe fn sid_text(sid: PSID) -> windows::core::Result<String> {
    // SAFETY: Windows allocates the text, which is freed once.
    unsafe {
        let mut text = PWSTR::null();
        ConvertSidToStringSidW(sid, &mut text)?;
        let sid = text.to_string();
        LocalFree(Some(HLOCAL(text.0.cast())));
        Ok(sid?)
    }
}

/// Make a file that only the user, SYSTEM and the Administrators can open, from its first moment on.
fn create_private(path: &Path) -> std::io::Result<File> {
    // one left by a crash may have another access list
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    // P: nothing is inherited from the folder
    let rights = HSTRING::from(format!("D:P(A;;FA;;;{})(A;;FA;;;SY)(A;;FA;;;BA)", user()?));
    // SAFETY: the descriptor is valid until it is freed, after the call that reads it; the handle goes to `File`.
    unsafe {
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        ConvertStringSecurityDescriptorToSecurityDescriptorW(&rights, 1, &mut descriptor, None)?;
        let attributes = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: false.into(),
        };
        let made = CreateFileW(
            &HSTRING::from(path),
            GENERIC_WRITE.0,
            FILE_SHARE_NONE,
            Some(&attributes),
            CREATE_NEW,
            FILE_ATTRIBUTE_NORMAL,
            None,
        );
        LocalFree(Some(HLOCAL(descriptor.0)));
        Ok(File::from_raw_handle(made?.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::word::cert;
    use windows::Win32::Security::Authorization::{ConvertStringSidToSidW, GetNamedSecurityInfoW, SE_FILE_OBJECT};
    use windows::Win32::Security::Cryptography::CERT_STORE_PROV_MEMORY;
    use windows::Win32::Security::{GetAce, ACCESS_ALLOWED_ACE, ACL, DACL_SECURITY_INFORMATION};
    use windows::Win32::System::Registry::RegDeleteTreeW;

    /// A registry key of the test, removed at its end.
    struct Key(String);

    impl Key {
        fn new(name: &str) -> Key {
            Key(format!(r"Software\Merlit-test-{name}-{}", std::process::id()))
        }

        fn system(&self) -> Windows {
            Windows {
                developer: format!(r"{}\Developer", self.0),
                run: format!(r"{}\Run", self.0),
                address: Address::default(),
                lock: None,
            }
        }
    }

    impl Drop for Key {
        fn drop(&mut self) {
            // SAFETY: the string outlives the call.
            let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(self.0.as_str())) };
        }
    }

    /// A TLS server of the test on a free port of loopback: answers the health request of the Word service
    /// with this certificate; returns the address. The thread ends with the test process.
    fn serve_health(cert: &cert::Cert, key: &str) -> Address {
        use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
        use std::io::{Read, Write};
        let der = rcgen::KeyPair::from_pem(key).unwrap().serialize_der();
        #[allow(deprecated)] // the test only needs a provider
        let provider = rustls::crypto::ring::default_provider();
        let config = rustls::ServerConfig::builder_with_provider(std::sync::Arc::new(provider))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![CertificateDer::from(cert.der.clone())], PrivatePkcs8KeyDer::from(der).into())
            .unwrap();
        let config = std::sync::Arc::new(config);
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = Address { port: listener.local_addr().unwrap().port(), ..Address::default() };
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut tls = rustls::StreamOwned::new(rustls::ServerConnection::new(config.clone()).unwrap(), stream);
                let mut request = [0u8; 4096];
                if tls.read(&mut request).is_ok() {
                    let body = format!("{{\"service\":\"{}\"}}", super::super::SERVICE);
                    let _ = write!(tls, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                    let _ = tls.flush();
                }
            }
        });
        address
    }

    // The service stays ours after the end date of its certificate: `enable` and `disable` must still find and stop it.
    #[test]
    fn a_service_with_an_expired_certificate_is_still_ours_and_nothing_else_is() {
        let dir = std::env::temp_dir().join(format!("merlit-word-expired-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (expired, key) = cert::make(chrono::Utc::now() - chrono::Duration::days(1000)).unwrap();
        let (stranger, _) = cert::make(chrono::Utc::now()).unwrap();
        let (ours, stranger_file) = (dir.join("cert.pem"), dir.join("stranger.pem"));
        std::fs::write(&ours, &expired.pem).unwrap();
        std::fs::write(&stranger_file, &stranger.pem).unwrap();
        let me = std::env::current_exe().unwrap();

        // the dates (refused), the strange certificate (refused), the one of ours (accepted)
        let address = serve_health(&expired, &key);
        assert!(!crate::word::answers(&address, &ours), "a check that carries data still looks at the dates");
        assert!(!crate::word::identifies(&address, &stranger_file), "another certificate is not ours");
        assert!(crate::word::identifies(&address, &ours));
        match holder(&address, &[stranger_file.clone(), ours.clone()], std::slice::from_ref(&me)) {
            Holder::Service { pid, .. } => assert_eq!(pid, std::process::id()),
            other => panic!("{other:?}"),
        }
        // its program is still looked at
        assert!(matches!(
            holder(&address, std::slice::from_ref(&ours), &[dir.join("other.exe")]),
            Holder::Other { merlit: false, .. }
        ));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_our_own_values_of_the_registry_change() {
        let key = Key::new("values");
        let pc = key.system();
        for (value, at) in [(Value::AddIn, &pc.developer), (Value::SignIn, &pc.run)] {
            assert_eq!(pc.value(value), Ok(None));
            assert_eq!(pc.set_value(value, None), Ok(()), "nothing to remove");
            write_value(at, "Other", Some("theirs")).unwrap();
            let text = "\"C:\\Program Files\\M\u{e9}rlit\\merlit.exe\" word serve";
            assert_eq!(pc.set_value(value, Some(text)), Ok(()));
            assert_eq!(pc.value(value), Ok(Some(text.into())));
            assert_eq!(pc.set_value(value, None), Ok(()));
            assert_eq!((pc.value(value), read_value(at, "Other")), (Ok(None), Ok(Some("theirs".into()))));
        }
    }

    #[test]
    fn a_certificate_is_found_by_its_own_bytes_and_not_by_its_name() {
        // SAFETY: a store in memory needs no name.
        let store = Store(
            unsafe { CertOpenStore(CERT_STORE_PROV_MEMORY, Default::default(), None, Default::default(), None) }
                .unwrap(),
        );
        let there = |der: &[u8]| store.find(der).unwrap().is_some();
        let now = chrono::Utc::now();
        let (ours, theirs) = (cert::make(now).unwrap().0.der, cert::make(now).unwrap().0.der);
        store.add(&theirs).unwrap();
        assert_eq!((there(&ours), store.remove(&ours)), (false, Ok(())));
        store.add(&ours).unwrap();
        assert!(there(&ours));
        assert_eq!((store.remove(&ours), there(&ours), there(&theirs)), (Ok(()), false, true));
        assert!(matches!(store.add(b"no certificate"), Err(Unconfirmed::Failed(_))));
    }

    #[test]
    fn a_refused_and_a_missing_answer_are_told_apart() {
        assert_eq!(unconfirmed(Error::from(ERROR_CANCELLED.to_hresult())), Unconfirmed::Refused);
        assert_eq!(within(Duration::from_secs(60), || Err(Unconfirmed::Refused)), Err(Unconfirmed::Refused));
        let (answer, wait) = mpsc::channel::<()>();
        let asked = within(Duration::from_millis(20), move || wait.recv().map_err(|_| Unconfirmed::Refused));
        assert_eq!(asked, Err(Unconfirmed::NoAnswer));
        drop(answer);
    }

    #[test]
    fn one_change_at_a_time() {
        let dir = std::env::temp_dir().join(format!("merlit-word-lock-{}", std::process::id()));
        let held = lock(&dir).unwrap();
        assert!(lock(&dir).unwrap_err().contains("already"));
        drop(held);
        drop(lock(&dir).unwrap());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_account_itself_is_out_of_reach() {
        assert!(Windows::new(false).is_err() && Windows::new(true).is_err() && Store::root().is_err());
        let real = Windows { developer: DEVELOPER.into(), run: RUN.into(), address: Address::default(), lock: None };
        // only what changes nothing, should it ever be let through
        assert!(real.value(Value::AddIn).is_err() && real.value(Value::SignIn).is_err());
        let der = cert::make(chrono::Utc::now()).unwrap().0.der;
        assert!(real.trusted(&der).is_err());
        assert!(matches!(real.untrust(&der), Err(Unconfirmed::Failed(why)) if why.contains("installed Merlit")));
    }

    /// The identifiers that a file lets in, and the rights of each.
    fn access(path: &Path) -> Vec<(String, u32)> {
        // SAFETY: the list lives as long as the descriptor, which is freed at the end; the entries are read by its count.
        unsafe {
            let (mut list, mut descriptor) = (std::ptr::null_mut::<ACL>(), PSECURITY_DESCRIPTOR::default());
            let read = GetNamedSecurityInfoW(
                &HSTRING::from(path),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                None,
                None,
                Some(&mut list),
                None,
                &mut descriptor,
            );
            assert_eq!(read, ERROR_SUCCESS);
            assert!(!list.is_null(), "no list: everybody may read it");
            let entry = |i: u16| {
                let mut entry = std::ptr::null_mut();
                GetAce(list, i.into(), &mut entry).unwrap();
                let entry = entry.cast::<ACCESS_ALLOWED_ACE>();
                assert_eq!((*entry).Header.AceType, 0, "an entry that allows");
                (sid_text(PSID((&raw mut (*entry).SidStart).cast())).unwrap(), (*entry).Mask)
            };
            let mut all: Vec<_> = (0..(*list).AceCount).map(entry).collect();
            LocalFree(Some(HLOCAL(descriptor.0)));
            all.sort();
            all
        }
    }

    #[test]
    fn only_the_user_and_the_system_can_read_the_key() {
        let dir = std::env::temp_dir().join(format!("merlit-word-key-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (path, key) = (dir.join("key.pem"), Key::new("key"));
        let well_known = |short: &str| {
            let mut sid = PSID::default();
            // SAFETY: Windows allocates the identifier, which is freed once.
            unsafe {
                ConvertStringSidToSidW(&HSTRING::from(short), &mut sid).unwrap();
                let text = sid_text(sid).unwrap();
                LocalFree(Some(HLOCAL(sid.0)));
                text
            }
        };
        let full = 0x001f_01ff; // FILE_ALL_ACCESS
        let mut expected = vec![(user().unwrap(), full), (well_known("SY"), full), (well_known("BA"), full)];
        expected.sort();
        // over a file with the rights of its folder, and over a half-written one
        std::fs::write(&path, "old").unwrap();
        std::fs::write(unfinished(&path), "half").unwrap();
        for text in ["secret", "next"] {
            key.system().write(&path, text.as_bytes(), true).unwrap();
            assert_eq!((std::fs::read_to_string(&path).unwrap(), access(&path)), (text.to_string(), expected.clone()));
            assert!(!unfinished(&path).exists());
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
