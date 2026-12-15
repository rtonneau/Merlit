use std::io::Write;
#[link(name = "kernel32")]
extern "system" {
    fn GetConsoleWindow() -> isize;
    fn GetConsoleProcessList(l: *mut u32, n: u32) -> u32;
    fn AttachConsole(pid: u32) -> i32;
    fn GetStdHandle(n: u32) -> isize;
}
fn main() {
    let out = std::env::args().nth(1).unwrap_or_default();
    unsafe {
        let mut l = [0u32; 8];
        let w = GetConsoleWindow();
        let n = GetConsoleProcessList(l.as_mut_ptr(), 8);
        let so = GetStdHandle(-11i32 as u32);
        let a = AttachConsole(u32::MAX);
        let w2 = GetConsoleWindow();
        let so2 = GetStdHandle(-11i32 as u32);
        let s = format!("consolewindow={w} procs={n} stdout={so} | after attach parent: ok={a} window={w2} stdout={so2}\n");
        if !out.is_empty() { std::fs::write(&out, &s).unwrap(); }
        else { print!("{s}"); let _=std::io::stdout().flush(); }
    }
    if std::env::args().nth(2).as_deref()==Some("sleep") { std::thread::sleep(std::time::Duration::from_secs(4)); }
}
