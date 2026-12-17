//! Turn the Word pane on and off for the Windows account: the certificate, the registration of the add-in, the
//! start of the Word service now and at sign-in. [`run`] is the one function for every program of Merlit.
//!
//! What touches Windows goes through [`System`]. Turning on is all or nothing: what was there before is read
//! first and put back when a step fails. The file `asked.pem` names every certificate that Windows was asked to
//! trust and that is not known to be gone; it is written before the question, so that neither a late click nor a
//! crash leaves a trusted certificate that Merlit does not know.

use std::fmt;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};

use super::cert::{self, Cert};
use super::{manifest, Address};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Action {
    Enable,
    Disable,
    Status,
}

/// The parts of the Word pane, as they are now.
#[derive(Debug, Clone, PartialEq)]
pub struct Status {
    /// Made, not close to its end, and trusted by Windows.
    pub certificate: bool,
    /// The end of the certificate, when there is one.
    pub expires: Option<DateTime<Utc>>,
    /// The certificate is close to its end, or past it: [`Action::Enable`] renews it.
    pub ends_soon: bool,
    /// Word knows the add-in.
    pub registered: bool,
    /// This program starts the service at sign-in.
    pub sign_in: bool,
    /// The service answers.
    pub running: bool,
    /// Something of the Word pane is on this account, be it complete or not.
    pub present: bool,
    /// What else the user should know.
    pub notes: Vec<String>,
}

impl Status {
    /// Is everything in place?
    pub fn on(&self) -> bool {
        self.certificate && self.registered && self.sign_in && self.running
    }

    /// Did the user turn it on? Also when a part of it is missing; not when only a question of Windows is left over.
    pub fn turned_on(&self) -> bool {
        self.certificate || self.registered || self.sign_in || self.running
    }
}

/// Turn the Word pane on or off, or look at it; the answer is the state after it. Blocks, for minutes when
/// Windows asks the user about the certificate. An error says what went wrong and what is left to do.
#[cfg(windows)]
pub fn run(action: Action) -> Result<Status, String> {
    account(action != Action::Status, |sys, place| {
        let notes = match action {
            Action::Enable => enable(sys, place, Utc::now())?,
            Action::Disable => disable(sys, place).map(|()| Vec::new())?,
            Action::Status => Vec::new(),
        };
        let mut status = status(sys, place, Utc::now())?;
        status.notes.splice(0..0, notes);
        Ok(status)
    })
}

/// `work` on the account of the user; `change`: while no other process of Merlit changes the Word pane.
#[cfg(windows)]
fn account<T>(change: bool, work: impl FnOnce(&dyn System, &Place) -> Result<T, String>) -> Result<T, String> {
    let sys = super::windows::Windows::new(change)?;
    let files = super::cert_files()?;
    let exe = std::env::current_exe().map_err(|e| format!("cannot find this copy of merlit: {e}"))?;
    work(&sys, &Place { dir: files.cert.parent().expect("a file in a folder"), exe: &exe })
}

/// Replace the program file with the Word service stopped: see [`stopped_during`]. With the Word pane off, only
/// the update runs.
#[cfg(windows)]
pub fn during_update<T>(update: impl FnOnce() -> T) -> Result<(T, Option<String>), String> {
    // a process that may not look at the account must still be able to update
    if super::windows::refusal().is_err() {
        return Ok((update(), None));
    }
    match account(false, service)? {
        Some(_) => account(true, |sys, place| stopped_during(sys, place, update)),
        None => Ok((update(), None)),
    }
}

#[cfg(not(windows))]
pub fn during_update<T>(update: impl FnOnce() -> T) -> Result<(T, Option<String>), String> {
    Ok((update(), None))
}

/// [`stop`] on the account of the user. Err also when a Merlit holds the port that cannot be told to be the
/// service: its program file stays in use.
#[cfg(windows)]
pub fn stop_service() -> Result<bool, String> {
    account(false, stuck)?;
    match account(false, service)? {
        Some(_) => account(true, |sys, place| Ok(stop(sys, place)?.is_some())),
        None => Ok(false),
    }
}

/// [`start`] on the account of the user.
#[cfg(windows)]
pub fn start_service() -> Result<bool, String> {
    account(false, start)
}

#[cfg(not(windows))]
pub fn stop_service() -> Result<bool, String> {
    Err(super::WINDOWS_ONLY.into())
}

#[cfg(not(windows))]
pub fn start_service() -> Result<bool, String> {
    Err(super::WINDOWS_ONLY.into())
}

#[cfg(not(windows))]
pub fn run(_: Action) -> Result<Status, String> {
    Err(super::WINDOWS_ONLY.into())
}

/// The two registry values of Merlit, both of the current user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Value {
    /// The path of the manifest, where Word looks for add-ins.
    AddIn,
    /// The command that Windows runs at sign-in.
    SignIn,
}

/// Who listens on the port of the service.
#[derive(Debug, Clone, PartialEq)]
pub enum Holder {
    Nobody,
    /// Our service: it runs one of the programs asked about and answers with one of our certificates.
    Service {
        pid: u32,
        exe: PathBuf,
    },
    /// Another program, or one that cannot be told for sure. `merlit`: it runs one of the programs asked about.
    Other {
        name: String,
        merlit: bool,
    },
}

/// Why Windows did not add or remove a trusted certificate.
#[derive(Debug, Clone, PartialEq)]
pub enum Unconfirmed {
    Refused,
    /// The time ran out; the question may still be on the screen.
    NoAnswer,
    Failed(String),
}

impl fmt::Display for Unconfirmed {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Unconfirmed::Refused => f.write_str("it was refused in the window of Windows"),
            Unconfirmed::NoAnswer => f.write_str("the question of Windows was not answered in time"),
            Unconfirmed::Failed(why) => f.write_str(why),
        }
    }
}

/// What the set-up needs of Windows. Certificates are given as their own bytes: their name says nothing.
pub trait System {
    fn trusted(&self, der: &[u8]) -> Result<bool, String>;
    /// Windows asks the user to confirm; waits for the answer, but not for ever.
    fn trust(&self, der: &[u8]) -> Result<(), Unconfirmed>;
    /// Windows asks here too.
    fn untrust(&self, der: &[u8]) -> Result<(), Unconfirmed>;
    fn value(&self, value: Value) -> Result<Option<String>, String>;
    /// None removes it.
    fn set_value(&self, value: Value, text: Option<&str>) -> Result<(), String>;
    /// Write the whole file or leave it as it was. `private`: only the user (and the system) can read it, from
    /// before the text is in it.
    fn write(&self, path: &Path, text: &[u8], private: bool) -> Result<(), String>;
    /// `certs`: files with the certificates that the service may have; `programs`: what it may run.
    fn holder(&self, certs: &[PathBuf], programs: &[PathBuf]) -> Holder;
    /// Start the service of this program, to go on after this process, and wait until it answers with this
    /// certificate. What it started does not run after a failure.
    fn start(&self, exe: &Path, cert: &Path) -> Result<(), String>;
    /// End the service that [`System::holder`] found.
    fn stop(&self, pid: u32, exe: &Path) -> Result<(), String>;
}

/// The folder of the files, and the program to start.
pub struct Place<'a> {
    pub dir: &'a Path,
    pub exe: &'a Path,
}

impl Place<'_> {
    fn cert(&self) -> PathBuf {
        self.dir.join("cert.pem")
    }

    fn key(&self) -> PathBuf {
        self.dir.join("key.pem")
    }

    fn manifest(&self) -> PathBuf {
        self.dir.join("manifest.xml")
    }

    fn asked(&self) -> PathBuf {
        self.dir.join("asked.pem")
    }

    /// What our registry value must hold.
    fn text(&self, value: Value) -> Result<String, String> {
        let manifest = self.manifest();
        let path = if value == Value::AddIn { &manifest } else { self.exe };
        let path =
            path.to_str().ok_or_else(|| format!("the path {} cannot be written in the registry", path.display()))?;
        if value == Value::AddIn {
            return Ok(path.into());
        }
        let command = format!("\"{path}\" word serve");
        // the limit Microsoft gives for a command of the Run key
        if command.encode_utf16().count() > 260 {
            return Err(format!("the path {path} is too long to be started at sign-in"));
        }
        Ok(command)
    }

    /// Who holds the port. The service may still be the one of a copy of Merlit that has moved since.
    fn holder(&self, sys: &dyn System, sign_in: Option<&str>) -> Holder {
        let programs: Vec<_> = std::iter::once(self.exe.to_path_buf()).chain(sign_in.and_then(program)).collect();
        sys.holder(&[self.cert(), self.asked()], &programs)
    }
}

/// The program in the command that starts the service at sign-in.
fn program(sign_in: &str) -> Option<PathBuf> {
    sign_in.strip_prefix('"')?.split('"').next().map(PathBuf::from)
}

/// The Word service that runs: its process and its program.
fn service(sys: &dyn System, place: &Place) -> Result<Option<(u32, PathBuf)>, String> {
    Ok(match place.holder(sys, sys.value(Value::SignIn)?.as_deref()) {
        Holder::Service { pid, exe } => Some((pid, exe)),
        _ => None,
    })
}

fn does_not_answer(name: &str) -> String {
    format!("{name} uses port {} but does not answer as the Word service: close it yourself", super::PORT)
}

/// Err when our program holds the port and does not answer as the service.
#[cfg_attr(not(windows), allow(dead_code))]
fn stuck(sys: &dyn System, place: &Place) -> Result<(), String> {
    match place.holder(sys, sys.value(Value::SignIn)?.as_deref()) {
        Holder::Other { name, merlit: true } => Err(does_not_answer(&name)),
        _ => Ok(()),
    }
}

/// Stop the Word service, which keeps its program file in use; its program, when it ran. Nothing else of the Word
/// pane changes.
pub fn stop(sys: &dyn System, place: &Place) -> Result<Option<PathBuf>, String> {
    let Some((pid, exe)) = service(sys, place)? else { return Ok(None) };
    sys.stop(pid, &exe)?;
    Ok(Some(exe))
}

/// Start the Word service, as at sign-in, when the Word pane is turned on and it does not run; did it start?
/// Windows asks nothing.
pub fn start(sys: &dyn System, place: &Place) -> Result<bool, String> {
    let sign_in = sys.value(Value::SignIn)?;
    let Some(exe) = sign_in.as_deref().and_then(program) else { return Ok(false) };
    match place.holder(sys, sign_in.as_deref()) {
        Holder::Nobody => sys.start(&exe, &place.cert()).map(|()| true),
        Holder::Service { .. } => Ok(false),
        Holder::Other { name, .. } => Err(format!("port {} of the Word service is used by {name}", super::PORT)),
    }
}

/// Run `update` with the Word service stopped, and start it again when it ran, also when the update failed. Err:
/// it could not be stopped, and the update did not run. The text: why the service does not run again.
pub fn stopped_during<T>(
    sys: &dyn System,
    place: &Place,
    update: impl FnOnce() -> T,
) -> Result<(T, Option<String>), String> {
    let stopped = stop(sys, place)?;
    let done = update();
    let failed = stopped.and_then(|exe| sys.start(&exe, &place.cert()).err());
    Ok((done, failed.map(|why| format!("the Word service does not run again: {why}; `merlit word enable` repairs it"))))
}

/// The bytes of a file; None when there is none.
fn bytes(path: &Path) -> Result<Option<Vec<u8>>, String> {
    match std::fs::read(path) {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("cannot read {}: {e}", path.display())),
    }
}

fn certificates(path: &Path) -> Result<Vec<Cert>, String> {
    Ok(cert::read(&String::from_utf8_lossy(&bytes(path)?.unwrap_or_default())))
}

fn remove(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(format!("cannot delete {}: {e}", path.display())),
        _ => Ok(()),
    }
}

/// Write down the certificates that Windows was asked to trust; no file for none.
fn write_asked(sys: &dyn System, place: &Place, certs: &[Cert]) -> Result<(), String> {
    if certs.is_empty() {
        return remove(&place.asked());
    }
    sys.write(&place.asked(), certs.iter().map(|c| c.pem.as_str()).collect::<String>().as_bytes(), false)
}

/// Take a certificate out of the trusted ones, when it is there.
fn untrust(sys: &dyn System, cert: &Cert) -> Result<(), String> {
    if !sys.trusted(&cert.der)? {
        return Ok(());
    }
    let answer = sys.untrust(&cert.der);
    if !sys.trusted(&cert.der)? {
        return Ok(());
    }
    Err(answer.err().map_or("Windows kept it".into(), |why| why.to_string()))
}

/// What was there before turning on.
struct Before {
    /// The certificate, its key and the manifest.
    files: Vec<(PathBuf, Option<Vec<u8>>)>,
    values: Vec<(Value, Option<String>)>,
    asked: Vec<Cert>,
    service: Option<(u32, PathBuf)>,
}

/// What turning on has done that the files and the registry do not show.
#[derive(Default)]
struct Done {
    asked: Option<Cert>,
    unanswered: bool,
    stopped: bool,
}

/// Turn the Word pane on, or put right what is there of it. Ok with what the user should still know.
pub fn enable(sys: &dyn System, place: &Place, now: DateTime<Utc>) -> Result<Vec<String>, String> {
    let sign_in = sys.value(Value::SignIn)?;
    let service = match place.holder(sys, sign_in.as_deref()) {
        Holder::Nobody => None,
        Holder::Service { pid, exe } => Some((pid, exe)),
        Holder::Other { name, .. } => {
            return Err(format!(
                "port {} of the Word service is used by {name}; close it and try again. Nothing was changed",
                super::PORT
            ))
        }
    };
    let files = [place.cert(), place.key(), place.manifest()]
        .into_iter()
        .map(|p| bytes(&p).map(|b| (p, b)))
        .collect::<Result<_, _>>()?;
    let values = vec![(Value::AddIn, sys.value(Value::AddIn)?), (Value::SignIn, sign_in)];
    let before = Before { files, values, asked: certificates(&place.asked())?, service };
    let mut done = Done::default();
    install(sys, place, now, &before, &mut done).map_err(|why| undo(sys, place, &before, &done, why))?;
    Ok(forget_old(sys, place))
}

fn install(
    sys: &dyn System,
    place: &Place,
    now: DateTime<Utc>,
    before: &Before,
    done: &mut Done,
) -> Result<(), String> {
    let values = [(Value::AddIn, place.text(Value::AddIn)?), (Value::SignIn, place.text(Value::SignIn)?)];
    std::fs::create_dir_all(place.dir).map_err(|e| format!("cannot make {}: {e}", place.dir.display()))?;
    let key = String::from_utf8_lossy(&bytes(&place.key())?.unwrap_or_default()).into_owned();
    let kept = certificates(&place.cert())?.into_iter().next().filter(|c| cert::usable(c, &key, now));
    let (cert, new_key) = match kept {
        Some(cert) => (cert, None),
        None => cert::make(now).map(|(cert, key)| (cert, Some(key)))?,
    };
    if !before.asked.contains(&cert) {
        write_asked(sys, place, &[before.asked.as_slice(), std::slice::from_ref(&cert)].concat())?;
    }
    if !sys.trusted(&cert.der)? {
        done.asked = Some(cert.clone());
        let answer = sys.trust(&cert.der);
        done.unanswered = answer == Err(Unconfirmed::NoAnswer);
        // looked at again: the click may have come just after the limit
        if !sys.trusted(&cert.der)? {
            return Err(format!(
                "the certificate is not trusted: {}",
                answer.err().map_or("Windows did not keep it".into(), |why| why.to_string())
            ));
        }
        done.unanswered = false;
    }
    if let Some(key) = new_key {
        sys.write(&place.key(), key.as_bytes(), true)?;
        sys.write(&place.cert(), cert.pem.as_bytes(), false)?;
    }
    sys.write(&place.manifest(), manifest::text(&Address::default()).as_bytes(), false)?;
    for (value, text) in &values {
        sys.set_value(*value, Some(text))?;
    }
    // always a new start: a service of before has the old certificate, or is of an older version
    if let Some((pid, exe)) = &before.service {
        done.stopped = true;
        sys.stop(*pid, exe)?;
    }
    sys.start(place.exe, &place.cert())
}

/// Put back what was there before; the error to show, with what could not be undone.
fn undo(sys: &dyn System, place: &Place, before: &Before, done: &Done, why: String) -> String {
    let mut left = Vec::new();
    for (value, text) in &before.values {
        if sys.value(*value).as_ref() != Ok(text) {
            left.extend(sys.set_value(*value, text.as_deref()).err());
        }
    }
    for (path, content) in &before.files {
        if bytes(path).as_ref() == Ok(content) {
            continue;
        }
        let put_back = match content {
            Some(content) => sys.write(path, content, *path == place.key()),
            None => remove(path),
        };
        left.extend(put_back.err());
    }
    if let (true, Some((_, exe))) = (done.stopped, &before.service) {
        // it runs still when it could not be stopped
        if place.holder(sys, before.values[1].1.as_deref()) == Holder::Nobody {
            left.extend(
                sys.start(exe, &place.cert())
                    .err()
                    .map(|e| format!("the Word service that ran before does not run again: {e}")),
            );
        }
    }
    let mut asked = before.asked.clone();
    if let Some(cert) = &done.asked {
        let removed = untrust(sys, cert);
        if (removed.is_err() || done.unanswered) && !asked.contains(cert) {
            asked.push(cert.clone());
        }
        left.extend(
            removed.err().map(|e| format!("the certificate is still trusted ({e}); `merlit word disable` removes it")),
        );
    }
    if certificates(&place.asked()).as_ref() != Ok(&asked) {
        left.extend(write_asked(sys, place, &asked).err());
    }
    // only when it is empty
    let _ = std::fs::remove_dir(place.dir);
    let late = if done.unanswered {
        ". If you still answer Yes to Windows, run `merlit word disable` to remove the certificate"
    } else {
        ""
    };
    match left.is_empty() {
        true => format!("{why}. The Word pane is as it was before{late}"),
        false => format!("{why}. Not undone: {}{late}", left.join("; ")),
    }
}

/// Remove the certificates that the current one replaces; what could not be removed, for the user.
fn forget_old(sys: &dyn System, place: &Place) -> Vec<String> {
    let forget = || -> Result<Vec<String>, String> {
        let current = certificates(&place.cert())?;
        let (mut asked, mut notes) = (Vec::new(), Vec::new());
        let all = certificates(&place.asked())?;
        for cert in &all {
            if !current.contains(cert) {
                let Err(why) = untrust(sys, cert) else { continue };
                notes.push(format!(
                    "an older certificate of the Word pane is still trusted ({why}); `merlit word enable` tries again"
                ));
            }
            asked.push(cert.clone());
        }
        if asked != all {
            write_asked(sys, place, &asked)?;
        }
        Ok(notes)
    };
    forget().unwrap_or_else(|why| vec![why])
}

/// Turn the Word pane off: everything that can be removed is, and the error names the rest.
pub fn disable(sys: &dyn System, place: &Place) -> Result<(), String> {
    let mut left = Vec::new();
    let sign_in = sys.value(Value::SignIn).unwrap_or_else(|why| {
        left.push(why);
        None
    });
    match place.holder(sys, sign_in.as_deref()) {
        Holder::Service { pid, exe } => left.extend(sys.stop(pid, &exe).err()),
        Holder::Other { name, merlit: true } => left.push(does_not_answer(&name)),
        _ => {}
    }
    for value in [Value::SignIn, Value::AddIn] {
        left.extend(sys.set_value(value, None).err());
    }
    // the key first: without it a certificate that stays trusted is of no use to anybody
    for path in [place.key(), place.manifest()] {
        left.extend(remove(&path).err());
    }
    for path in [place.key(), place.manifest(), place.cert(), place.asked()] {
        left.extend(remove(&unfinished(&path)).err());
    }
    let forgotten = forget_all(sys, place, &mut left);
    left.extend(forgotten.err());
    let _ = std::fs::remove_dir(place.dir);
    match left.is_empty() {
        true => Ok(()),
        false => Err(format!(
            "the Word pane is not removed completely: {}. Run `merlit word disable` again",
            left.join("; ")
        )),
    }
}

/// Remove every certificate of ours; the ones that stay trusted stay in `asked.pem` for the next time.
fn forget_all(sys: &dyn System, place: &Place, left: &mut Vec<String>) -> Result<(), String> {
    let mut certs = certificates(&place.asked())?;
    for cert in certificates(&place.cert())? {
        if !certs.contains(&cert) {
            certs.push(cert);
        }
    }
    let mut kept = Vec::new();
    for cert in certs {
        if let Err(why) = untrust(sys, &cert) {
            left.push(format!("the certificate is still trusted: {why}"));
            kept.push(cert);
        }
    }
    write_asked(sys, place, &kept)?;
    remove(&place.cert())
}

/// Where [`System::write`] writes a file before it takes its place.
pub fn unfinished(path: &Path) -> PathBuf {
    path.with_extension("new")
}

pub fn status(sys: &dyn System, place: &Place, now: DateTime<Utc>) -> Result<Status, String> {
    let current = certificates(&place.cert())?.into_iter().next();
    let key = String::from_utf8_lossy(&bytes(&place.key())?.unwrap_or_default()).into_owned();
    let certificate = match &current {
        Some(c) => cert::usable(c, &key, now) && sys.trusted(&c.der)?,
        None => false,
    };
    let mut notes = Vec::new();
    for cert in certificates(&place.asked())? {
        if Some(&cert) != current.as_ref() && sys.trusted(&cert.der)? {
            notes.push("Windows trusts a certificate that the Word pane does not use: `merlit word enable` or `disable` removes it".into());
        }
    }
    let (add_in, sign_in) = (sys.value(Value::AddIn)?, sys.value(Value::SignIn)?);
    let registered = add_in.is_some() && add_in == place.text(Value::AddIn).ok() && place.manifest().is_file();
    let starts_this = sign_in.is_some() && sign_in == place.text(Value::SignIn).ok();
    if let (Some(command), false) = (&sign_in, starts_this) {
        notes.push(format!("another copy of Merlit starts at sign-in: {command}"));
    }
    let holder = place.holder(sys, sign_in.as_deref());
    let running = matches!(holder, Holder::Service { .. });
    if let Holder::Other { name, .. } = holder {
        notes.push(format!("port {} of the Word service is used by {name}", super::PORT));
    }
    let files = [place.cert(), place.key(), place.manifest(), place.asked()];
    Ok(Status {
        certificate,
        expires: current.as_ref().and_then(cert::expires),
        ends_soon: current.as_ref().is_some_and(|c| cert::ends_soon(c, now)),
        registered,
        sign_in: starts_this,
        running,
        present: running || add_in.is_some() || sign_in.is_some() || files.iter().any(|p| p.exists()),
        notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;
    use std::cell::{Cell, RefCell};
    use std::collections::{BTreeMap, BTreeSet};

    /// A computer of the tests: what Windows holds, and the files in a folder of the test.
    struct Fake {
        dir: PathBuf,
        world: RefCell<World>,
        calls: Cell<usize>,
        /// The calls that fail, counted from 1.
        failing: RefCell<std::ops::Range<usize>>,
        /// What the user answers to Windows, and how often Windows asked.
        answer: RefCell<Result<(), Unconfirmed>>,
        questions: Cell<usize>,
    }

    #[derive(Debug, Clone, Default, PartialEq)]
    struct World {
        trusted: BTreeSet<Vec<u8>>,
        values: BTreeMap<Value, String>,
        /// The program of the service and the certificate it has read.
        running: Option<(PathBuf, String)>,
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    const NEW: &str = r"C:\Program Files\Merlit\merlit.exe";
    const OLD: &str = r"C:\old\merlit.exe";

    impl Fake {
        fn new(name: &str) -> Fake {
            let dir = std::env::temp_dir().join(format!("merlit-word-setup-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            Fake {
                dir,
                world: RefCell::default(),
                calls: Cell::new(0),
                failing: RefCell::new(0..0),
                answer: RefCell::new(Ok(())),
                questions: Cell::new(0),
            }
        }

        /// A Word pane turned on by a copy of Merlit that is elsewhere now, with a certificate close to its end.
        fn old(name: &str) -> Fake {
            let pc = Fake::new(name);
            pc.enable_as(OLD, Utc::now() - Duration::days(715)).unwrap();
            pc
        }

        fn step(&self) -> Result<(), String> {
            self.calls.set(self.calls.get() + 1);
            match self.failing.borrow().contains(&self.calls.get()) {
                true => Err(format!("step {} failed", self.calls.get())),
                false => Ok(()),
            }
        }

        fn fail(&self, calls: std::ops::Range<usize>) {
            self.calls.set(0);
            *self.failing.borrow_mut() = calls;
        }

        fn enable_as(&self, exe: &str, now: DateTime<Utc>) -> Result<Vec<String>, String> {
            enable(self, &Place { dir: &self.dir, exe: Path::new(exe) }, now)
        }

        fn enable(&self) -> Result<Vec<String>, String> {
            self.enable_as(NEW, Utc::now())
        }

        fn disable(&self) -> Result<(), String> {
            disable(self, &Place { dir: &self.dir, exe: Path::new(NEW) })
        }

        fn status(&self) -> Status {
            status(self, &Place { dir: &self.dir, exe: Path::new(NEW) }, Utc::now()).unwrap()
        }

        /// The files by name; None without the folder.
        fn files(&self) -> Option<BTreeMap<String, Vec<u8>>> {
            let dir = std::fs::read_dir(&self.dir).ok()?;
            Some(
                dir.flatten()
                    .map(|f| (f.file_name().into_string().unwrap(), std::fs::read(f.path()).unwrap()))
                    .collect(),
            )
        }

        fn names(&self) -> Vec<String> {
            self.files().unwrap_or_default().into_keys().collect()
        }

        /// Everything: the files and what Windows holds.
        fn all(&self) -> All {
            (self.files(), self.world.borrow().clone())
        }

        fn text(&self, file: &str) -> String {
            std::fs::read_to_string(self.dir.join(file)).unwrap()
        }
    }

    type All = (Option<BTreeMap<String, Vec<u8>>>, World);

    const NOTHING: fn() -> All = || (None, World::default());

    impl System for Fake {
        fn trusted(&self, der: &[u8]) -> Result<bool, String> {
            self.step()?;
            Ok(self.world.borrow().trusted.contains(der))
        }

        fn trust(&self, der: &[u8]) -> Result<(), Unconfirmed> {
            self.questions.set(self.questions.get() + 1);
            assert!(
                certificates(&self.dir.join("asked.pem")).unwrap().iter().any(|c| c.der == der),
                "written down before the question"
            );
            self.step().map_err(Unconfirmed::Failed)?;
            self.answer.borrow().clone()?;
            self.world.borrow_mut().trusted.insert(der.to_vec());
            Ok(())
        }

        fn untrust(&self, der: &[u8]) -> Result<(), Unconfirmed> {
            self.questions.set(self.questions.get() + 1);
            self.step().map_err(Unconfirmed::Failed)?;
            self.answer.borrow().clone()?;
            assert!(self.world.borrow_mut().trusted.remove(der));
            Ok(())
        }

        fn value(&self, value: Value) -> Result<Option<String>, String> {
            self.step()?;
            Ok(self.world.borrow().values.get(&value).cloned())
        }

        fn set_value(&self, value: Value, text: Option<&str>) -> Result<(), String> {
            self.step()?;
            let values = &mut self.world.borrow_mut().values;
            match text {
                Some(text) => values.insert(value, text.into()),
                None => values.remove(&value),
            };
            Ok(())
        }

        fn write(&self, path: &Path, text: &[u8], private: bool) -> Result<(), String> {
            assert_eq!(private, path.ends_with("key.pem"));
            self.step()?;
            std::fs::write(path, text).map_err(|e| e.to_string())
        }

        fn holder(&self, certs: &[PathBuf], programs: &[PathBuf]) -> Holder {
            let Some((exe, cert)) = self.world.borrow().running.clone() else { return Holder::Nobody };
            let merlit = programs.contains(&exe);
            match merlit && certs.iter().any(|f| std::fs::read_to_string(f).is_ok_and(|t| t.contains(&cert))) {
                true => Holder::Service { pid: 7, exe },
                false => Holder::Other { name: "some.exe (process 7)".into(), merlit },
            }
        }

        fn start(&self, exe: &Path, cert: &Path) -> Result<(), String> {
            self.step()?;
            let pem = std::fs::read_to_string(cert).unwrap();
            let own = cert::read(&pem).remove(0);
            assert!(
                cert::usable(&own, &self.text("key.pem"), cert::expires(&own).unwrap() - Duration::days(60)),
                "the key of this certificate"
            );
            let running = self.world.borrow_mut().running.replace((exe.into(), pem));
            assert_eq!(running, None, "the port is free");
            Ok(())
        }

        fn stop(&self, pid: u32, exe: &Path) -> Result<(), String> {
            assert_eq!((pid, Some(exe)), (7, self.world.borrow().running.as_ref().map(|r| r.0.as_path())));
            self.step()?;
            self.world.borrow_mut().running = None;
            Ok(())
        }
    }

    // scenario: word-citations/Enabling sets everything up
    // scenario: word-citations/Disabling removes everything
    #[test]
    fn enabling_sets_everything_up_and_disabling_removes_it() {
        let pc = Fake::new("all");
        assert!(!pc.status().present);
        assert_eq!(pc.enable(), Ok(vec![]));
        let status = pc.status();
        assert!(status.on() && status.notes.is_empty(), "{status:?}");
        assert_eq!(pc.names(), ["asked.pem", "cert.pem", "key.pem", "manifest.xml"]);
        let world = pc.world.borrow().clone();
        assert_eq!(world.values[&Value::SignIn], format!("\"{NEW}\" word serve"));
        assert_eq!(world.values[&Value::AddIn], pc.dir.join("manifest.xml").to_str().unwrap());
        assert_eq!(world.trusted.into_iter().collect::<Vec<_>>(), [cert::read(&pc.text("cert.pem"))[0].der.clone()]);

        // again: the same certificate, and no question
        let before = pc.all();
        assert_eq!((pc.enable(), pc.all(), pc.questions.get()), (Ok(vec![]), before, 1));

        assert_eq!((pc.disable(), pc.all()), (Ok(()), NOTHING()));
        assert_eq!((pc.disable(), pc.questions.get()), (Ok(()), 2), "nothing left to ask about");
    }

    // scenario: word-citations/Failed enabling leaves nothing behind
    #[test]
    fn a_failure_at_any_step_puts_back_what_was_there() {
        for (name, make) in [("fresh", Fake::new as fn(&str) -> Fake), ("over", Fake::old)] {
            let mut failed = 0;
            for step in 1.. {
                let pc = make(name);
                let before = pc.all();
                pc.fail(step..step + 1);
                match pc.enable() {
                    Ok(_) if pc.calls.get() < step => break,
                    // on already: only an old certificate was not cleared away
                    Ok(notes) => assert!(!notes.is_empty() && pc.status().on(), "{name} {step}"),
                    Err(why) => {
                        assert!(why.contains(&format!("step {step} failed")), "{why}");
                        assert_eq!(pc.all(), before, "{name}: {why}");
                        failed += 1;
                    }
                }
            }
            assert!(failed >= 10, "{name}: {failed} steps");
        }
    }

    // scenario: word-citations/Failed enabling leaves nothing behind
    #[test]
    fn a_refused_certificate_leaves_nothing_behind() {
        for (name, make) in [("refused", Fake::new as fn(&str) -> Fake), ("refused-over", Fake::old)] {
            let pc = make(name);
            let before = pc.all();
            *pc.answer.borrow_mut() = Err(Unconfirmed::Refused);
            let why = pc.enable().unwrap_err();
            assert!(why.contains("refused in the window of Windows") && why.contains("as it was before"), "{why}");
            assert_eq!(pc.all(), before);
        }
    }

    // scenario: word-citations/Failed enabling leaves nothing behind
    #[test]
    fn a_question_without_an_answer_leaves_nothing_and_a_late_click_is_seen() {
        let pc = Fake::new("late");
        *pc.answer.borrow_mut() = Err(Unconfirmed::NoAnswer);
        let why = pc.enable().unwrap_err();
        assert!(why.contains("not answered in time") && why.contains("`merlit word disable`"), "{why}");
        // only the note of the certificate that was asked about, without its key
        assert_eq!((pc.names(), pc.world.borrow().clone()), (vec!["asked.pem".to_string()], World::default()));

        let late = cert::read(&pc.text("asked.pem")).remove(0);
        pc.world.borrow_mut().trusted.insert(late.der);
        assert_eq!(pc.status().notes.len(), 1);
        *pc.answer.borrow_mut() = Ok(());
        assert_eq!((pc.disable(), pc.all()), (Ok(()), NOTHING()));
    }

    // The certificate passed its end date while the service ran: it is still found, stopped and replaced.
    #[test]
    fn an_installation_past_the_end_date_is_enabled_again_and_disabled() {
        let pc = Fake::new("expired");
        pc.enable_as(OLD, Utc::now() - Duration::days(800)).unwrap();
        assert!(cert::expires(&cert::read(&pc.text("cert.pem"))[0]).unwrap() < Utc::now());
        assert!(pc.world.borrow().running.is_some());

        assert_eq!(pc.enable(), Ok(vec![]));
        let status = pc.status();
        assert!(status.on() && status.notes.is_empty(), "{status:?}");
        assert_eq!(pc.world.borrow().running.as_ref().map(|r| r.0.clone()), Some(PathBuf::from(NEW)));
        assert_eq!(pc.world.borrow().trusted.len(), 1, "the old certificate is gone");

        let old = Fake::new("expired-disable");
        old.enable_as(OLD, Utc::now() - Duration::days(800)).unwrap();
        assert_eq!((old.disable(), old.all()), (Ok(()), NOTHING()));
    }

    #[test]
    fn what_cannot_be_undone_is_said_and_removed_later() {
        let mut stuck = 0;
        for step in 1.. {
            let pc = Fake::new("stuck");
            // from this step on all fails, the undo too
            pc.fail(step..usize::MAX);
            let Err(why) = pc.enable() else { break };
            if !pc.world.borrow().trusted.is_empty() {
                assert!(why.contains("Not undone") && why.contains("the certificate is still trusted"), "{why}");
                stuck += 1;
            }
            pc.fail(0..0);
            assert_eq!((pc.disable(), pc.all()), (Ok(()), NOTHING()), "{step}");
        }
        assert!(stuck >= 5, "{stuck}");
    }

    #[test]
    fn a_certificate_that_stays_trusted_is_removed_by_the_next_disable() {
        let pc = Fake::new("kept");
        pc.enable().unwrap();
        *pc.answer.borrow_mut() = Err(Unconfirmed::Refused);
        let why = pc.disable().unwrap_err();
        assert!(
            why.contains("the certificate is still trusted: it was refused")
                && why.contains("`merlit word disable` again"),
            "{why}"
        );
        let world = pc.world.borrow().clone();
        assert_eq!((pc.names(), world.values.len(), world.running), (vec!["asked.pem".to_string()], 0, None));
        *pc.answer.borrow_mut() = Ok(());
        assert_eq!((pc.disable(), pc.all()), (Ok(()), NOTHING()));
    }

    // scenario: word-citations/Expiring certificate is renewed
    #[test]
    fn an_old_installation_is_replaced() {
        let pc = Fake::old("replaced");
        let old = pc.text("cert.pem");
        let status = pc.status();
        assert!(
            status.ends_soon && status.turned_on() && !status.certificate && status.expires.unwrap() > Utc::now(),
            "{status:?}"
        );
        assert_eq!(pc.enable(), Ok(vec![]));
        assert!(
            !pc.status().ends_soon
                && pc.status().on()
                && pc.text("cert.pem") != old
                && pc.text("asked.pem") == pc.text("cert.pem")
        );
        let world = pc.world.borrow().clone();
        assert_eq!((world.trusted.len(), world.running.unwrap().0), (1, PathBuf::from(NEW)));
    }

    #[test]
    fn the_service_stops_and_starts_without_a_question_and_a_pane_that_is_off_stays_off() {
        let pc = Fake::new("update");
        let place = Place { dir: &pc.dir, exe: Path::new(NEW) };
        assert_eq!((stop(&pc, &place), start(&pc, &place), pc.all()), (Ok(None), Ok(false), NOTHING()));
        assert!(!pc.status().turned_on());

        pc.enable().unwrap();
        let on = pc.all();
        assert_eq!((start(&pc, &place), pc.all()), (Ok(false), on.clone()), "it runs already");
        assert_eq!(stop(&pc, &place), Ok(Some(NEW.into())));
        assert_eq!((pc.world.borrow().running.clone(), pc.status().turned_on()), (None, true));
        assert_eq!((start(&pc, &place), pc.all(), pc.questions.get()), (Ok(true), on, 1));

        // something else took the port meanwhile
        pc.world.borrow_mut().running = Some((r"C:\other\server.exe".into(), "its own".into()));
        assert_eq!((stop(&pc, &place), stuck(&pc, &place)), (Ok(None), Ok(())));
        assert!(start(&pc, &place).unwrap_err().contains("used by some.exe"));
        // our own program, which does not answer with our certificate
        pc.world.borrow_mut().running = Some((NEW.into(), "another".into()));
        assert!(stuck(&pc, &place).unwrap_err().contains("close it yourself"));
    }

    #[test]
    fn what_is_half_removed_is_put_right() {
        let damages: [fn(&Fake); 6] = [
            |pc| std::fs::remove_file(pc.dir.join("key.pem")).unwrap(),
            |pc| std::fs::remove_file(pc.dir.join("cert.pem")).unwrap(),
            |pc| std::fs::remove_file(pc.dir.join("asked.pem")).unwrap(),
            |pc| pc.world.borrow_mut().trusted.clear(),
            |pc| pc.world.borrow_mut().values.clear(),
            |pc| pc.world.borrow_mut().running = None,
        ];
        for (i, damage) in damages.into_iter().enumerate() {
            let pc = Fake::new("half");
            pc.enable().unwrap();
            damage(&pc);
            assert_eq!(pc.enable(), Ok(vec![]), "{i}");
            assert!(pc.status().on() && pc.world.borrow().trusted.len() == 1, "{i}");
            damage(&pc);
            assert_eq!((pc.disable(), pc.all()), (Ok(()), NOTHING()), "{i}");
        }
    }

    #[test]
    fn another_program_on_the_port_is_left_alone() {
        let pc = Fake::new("port");
        pc.world.borrow_mut().running = Some((r"C:\other\server.exe".into(), "its own".into()));
        let before = pc.all();
        let why = pc.enable().unwrap_err();
        assert!(why.contains("used by some.exe (process 7)"), "{why}");
        assert_eq!((pc.disable(), pc.all(), pc.questions.get()), (Ok(()), before, 0));
        // our program, but it does not answer as the service: said, and not ended
        pc.world.borrow_mut().running = Some((NEW.into(), "unknown".into()));
        assert!(pc.disable().unwrap_err().contains("close it yourself"));
        assert!(pc.world.borrow().running.is_some());
    }
}
