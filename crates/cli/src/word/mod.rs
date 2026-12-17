//! What the programs of Merlit share about the Word pane (ADR 0023): where the Word service
//! (`merlit word serve`, crate `merlit-word`) answers, its certificate files, whether it runs, and the
//! add-in [`manifest`] that tells Word where the pane is. [`setup`] turns the pane on and off.

use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub mod cert;
pub mod manifest;
pub mod setup;
#[cfg(windows)]
pub mod windows;

/// What the commands say on another system.
pub const WINDOWS_ONLY: &str = "the Word pane is for Word on Windows only";

/// How the pane is served. This is the one place that sets it: the service, its guard and the manifest all
/// follow the [`Address`].
pub const SCHEME: Scheme = Scheme::Https;
/// The fixed port of the Word service: the manifest that Word reads holds it.
pub const PORT: u16 = 7879;
/// What the service calls itself in `/api/health`.
pub const SERVICE: &str = "merlit-word";
/// The page Word shows.
pub const PAGE: &str = "word.html";

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Scheme {
    Https,
    /// To check the pane without a certificate.
    #[cfg(debug_assertions)]
    Http,
}

/// Where the Word service answers; always on loopback.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Address {
    pub scheme: Scheme,
    pub port: u16,
}

impl Default for Address {
    fn default() -> Address {
        Address { scheme: SCHEME, port: PORT }
    }
}

impl Address {
    /// The only `Host` it accepts.
    pub fn host(&self) -> String {
        format!("localhost:{}", self.port)
    }

    /// The only web origin it accepts.
    pub fn origin(&self) -> String {
        let scheme = match self.scheme {
            Scheme::Https => "https",
            #[cfg(debug_assertions)]
            Scheme::Http => "http",
        };
        format!("{scheme}://{}", self.host())
    }

    pub fn socket(&self) -> SocketAddr {
        (Ipv4Addr::LOCALHOST, self.port).into()
    }

    /// `localhost` can also mean `::1`: the service listens there too, where the machine has IPv6.
    pub fn socket_v6(&self) -> SocketAddr {
        (Ipv6Addr::LOCALHOST, self.port).into()
    }
}

/// The certificate of the service and its private key, both PEM, in the state folder of the machine (not of
/// one Data root).
#[derive(Debug, Clone, PartialEq)]
pub struct CertFiles {
    pub cert: PathBuf,
    pub key: PathBuf,
}

pub fn cert_files() -> Result<CertFiles, String> {
    let dir = crate::dataroot::state_dir()?.join("word");
    Ok(CertFiles { cert: dir.join("cert.pem"), key: dir.join("key.pem") })
}

/// Does the Word service answer at this address? Over HTTPS only the certificates in the file `cert`
/// are trusted, dates included, so another program cannot pass for it. Blocks for some seconds at most; not for an async task.
pub fn answers(address: &Address, cert: &Path) -> bool {
    health(address, cert, false)
}

/// Is it our service that answers at this address, even with a certificate whose end date has passed? Only
/// to name the process that holds the port: the certificate shown must be byte for byte one of those in
/// the file `cert` and prove its key in the handshake, but its dates are not looked at. A connection that
/// carries data is made with [`answers`]' check, never with this one.
pub fn identifies(address: &Address, cert: &Path) -> bool {
    health(address, cert, true)
}

fn health(address: &Address, cert: &Path, ignore_dates: bool) -> bool {
    let health = || -> Option<serde_json::Value> {
        let mut client = reqwest::blocking::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .tls_built_in_root_certs(false)
            .resolve("localhost", address.socket())
            .timeout(Duration::from_secs(5));
        if address.scheme == Scheme::Https {
            if ignore_dates {
                client = client.use_preconfigured_tls(same_certificate::config(&cert::read(
                    &std::fs::read_to_string(cert).ok()?,
                ))?);
            } else {
                for trusted in reqwest::Certificate::from_pem_bundle(&std::fs::read(cert).ok()?).ok()? {
                    client = client.add_root_certificate(trusted);
                }
            }
        }
        let origin = address.origin();
        let answer = client.build().ok()?.get(format!("{origin}/api/health")).header("origin", origin).send().ok()?;
        serde_json::from_str(&answer.text().ok()?).ok()
    };
    health().is_some_and(|h| h["service"] == SERVICE)
}

/// A TLS client that accepts a server certificate when it is one of ours, whatever its dates.
mod same_certificate {
    use super::cert::Cert;
    use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
    use rustls::crypto::{ring, verify_tls12_signature, verify_tls13_signature, CryptoProvider};
    use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
    use rustls::{ClientConfig, DigitallySignedStruct, Error, SignatureScheme};
    use std::sync::Arc;

    #[derive(Debug)]
    struct Verifier {
        ours: Vec<Vec<u8>>,
        provider: Arc<CryptoProvider>,
    }

    impl ServerCertVerifier for Verifier {
        fn verify_server_cert(
            &self,
            end: &CertificateDer<'_>,
            _: &[CertificateDer<'_>],
            _: &ServerName<'_>,
            _: &[u8],
            _: UnixTime,
        ) -> Result<ServerCertVerified, Error> {
            match self.ours.iter().any(|der| der.as_slice() == end.as_ref()) {
                true => Ok(ServerCertVerified::assertion()),
                false => Err(Error::General("not a certificate of Merlit".into())),
            }
        }

        // the server must still prove that it holds the key of that certificate
        fn verify_tls12_signature(
            &self,
            message: &[u8],
            cert: &CertificateDer<'_>,
            dss: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, Error> {
            verify_tls12_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
        }

        fn verify_tls13_signature(
            &self,
            message: &[u8],
            cert: &CertificateDer<'_>,
            dss: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, Error> {
            verify_tls13_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
        }

        fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
            self.provider.signature_verification_algorithms.supported_schemes()
        }
    }

    /// None when there is no certificate to compare with.
    pub fn config(ours: &[Cert]) -> Option<ClientConfig> {
        if ours.is_empty() {
            return None;
        }
        // deprecated for its lack of post-quantum key exchange; this client only verifies signatures on loopback
        #[allow(deprecated)]
        let provider = Arc::new(ring::default_provider());
        let verifier = Verifier { ours: ours.iter().map(|c| c.der.clone()).collect(), provider: provider.clone() };
        let config = ClientConfig::builder_with_provider(provider).with_safe_default_protocol_versions().ok()?;
        Some(config.dangerous().with_custom_certificate_verifier(Arc::new(verifier)).with_no_client_auth())
    }
}

/// The program that listens on this port of loopback (127.0.0.1 or ::1, or both), as `name.exe (process 1234)`;
/// None when the system does not tell.
#[cfg(windows)]
pub fn port_program(port: u16) -> Option<String> {
    let (pid, path) = port_holder(port)?;
    Some(match path.as_deref().and_then(Path::file_name) {
        Some(name) => format!("{} (process {pid})", name.to_string_lossy()),
        None => format!("process {pid}"),
    })
}

/// The process that listens on this port of loopback, and the path of its program when Windows tells it.
#[cfg(windows)]
fn port_holder(port: u16) -> Option<(u32, Option<PathBuf>)> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCPROW_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER,
    };
    use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

    /// The listeners of one family: (on loopback, not only on any address, process) for this port.
    /// `row`: size of a row in 32-bit words; `addr`: the words of its local address (`::1` ends with 1 in the
    /// last byte of its 4 words, `0.0.0.0` and `::` are all zero); `at`: where the port and the process are.
    fn listeners(
        family: u32,
        row: usize,
        addr: std::ops::Range<usize>,
        at: (usize, usize),
        loopback: &[u32],
        port: u16,
    ) -> Vec<(bool, u32)> {
        // the table is a count, then the rows, all of 32-bit numbers
        let mut table: Vec<u32> = vec![0; 4096];
        let mut size = (table.len() * 4) as u32;
        // SAFETY: `size` is the length of `table` in bytes, as the call demands.
        while unsafe {
            GetExtendedTcpTable(table.as_mut_ptr().cast(), &mut size, 0, family, TCP_TABLE_OWNER_PID_LISTENER, 0)
        } != 0
        {
            // it asks for more room, else it failed
            if size as usize <= table.len() * 4 {
                return Vec::new();
            }
            table.resize(size as usize / 4 + 1, 0);
            size = (table.len() * 4) as u32;
        }
        let rows = table[1..].chunks_exact(row).take(table[0] as usize);
        rows.filter(|r| u16::from_be(r[at.0] as u16) == port)
            .filter_map(|r| match &r[addr.clone()] {
                a if a == loopback => Some((true, r[at.1])),
                a if a.iter().all(|w| *w == 0) => Some((false, r[at.1])),
                _ => None,
            })
            .collect()
    }

    // a v4 row: state, local address, local port, remote address, remote port, process
    let v4 = listeners(
        AF_INET as u32,
        std::mem::size_of::<MIB_TCPROW_OWNER_PID>() / 4,
        1..2,
        (2, 5),
        &[u32::from_ne_bytes([127, 0, 0, 1])],
        port,
    );
    // a v6 row: local address (4 words), scope, local port, remote address (4), scope, port, state, process
    let v6 = listeners(
        AF_INET6 as u32,
        std::mem::size_of::<MIB_TCP6ROW_OWNER_PID>() / 4,
        0..4,
        (5, 13),
        &[0, 0, 0, u32::from_ne_bytes([0, 0, 0, 1])],
        port,
    );
    let pid = v4.into_iter().chain(v6).max_by_key(|(loopback, _)| *loopback)?.1;

    // SAFETY: the handle is checked before its use and closed once.
    let path = unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        (!process.is_null()).then(|| {
            let path = program_path(process);
            CloseHandle(process);
            path
        })
    };
    Some((pid, path.flatten()))
}

/// The path of the program that a process runs.
///
/// # Safety
/// `process` is an open handle with the right to query it.
#[cfg(windows)]
unsafe fn program_path(process: windows_sys::Win32::Foundation::HANDLE) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let mut path = vec![0u16; 32 * 1024]; // the longest path of Windows
    let mut len = path.len() as u32;
    // SAFETY: `len` is the length of `path`.
    let named = unsafe {
        windows_sys::Win32::System::Threading::QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut len)
    } != 0;
    named.then(|| std::ffi::OsString::from_wide(&path[..len as usize]).into())
}

#[cfg(not(windows))]
pub fn port_program(_: u16) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_address_is_https_on_loopback_and_the_certificate_is_outside_every_data_root() {
        let a = Address::default();
        assert_eq!((a.origin(), a.host()), ("https://localhost:7879".into(), "localhost:7879".into()));
        assert!(a.socket().ip().is_loopback());
        assert_eq!(cert_files().unwrap().key, crate::dataroot::state_dir().unwrap().join("word").join("key.pem"));
    }

    #[cfg(windows)]
    #[test]
    fn the_program_that_holds_a_port_is_named() {
        let held = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let name = port_program(held.local_addr().unwrap().port()).unwrap();
        assert!(
            name.starts_with("merlit_cli") && name.ends_with(&format!("(process {})", std::process::id())),
            "{name}"
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_program_on_the_ipv6_loopback_is_named_too() {
        // a machine without IPv6 has nothing to test
        let Ok(held) = std::net::TcpListener::bind((Ipv6Addr::LOCALHOST, 0)) else { return };
        let name = port_program(held.local_addr().unwrap().port()).unwrap();
        assert!(name.ends_with(&format!("(process {})", std::process::id())), "{name}");
    }
}
