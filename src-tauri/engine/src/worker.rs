//! Only the erasing itself runs with administrator rights. The app starts a
//! second copy of itself for that, and the two talk over a loopback socket.
//! If either side goes away, the job stops.

use crate::{cancelled, platform, Event, Job, Outcome, Sink};
use anyhow::{bail, Context, Result};
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub const FLAG: &str = "--erase-helper";
const CUT_SHORT: &str = "The erase stopped before it finished. The drive is only partly overwritten.";

/// Call first in main(). Returns true if this process was the helper.
pub fn intercept() -> bool {
    let args: Vec<String> = std::env::args().collect();
    let Some(i) = args.iter().position(|a| a == FLAG) else { return false };
    if let (Some(port), Some(token)) = (args.get(i + 1).and_then(|p| p.parse().ok()), args.get(i + 2)) {
        let _ = helper(port, token);
    }
    true
}

fn send(w: &mut impl Write, v: &impl serde::Serialize) -> std::io::Result<()> {
    let mut line = serde_json::to_vec(v)?;
    line.push(b'\n');
    w.write_all(&line)
}

pub fn helper(port: u16, token: &str) -> Result<()> {
    let stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
    let mut out = stream.try_clone()?;
    out.write_all(format!("{token}\n").as_bytes())?;
    let mut input = BufReader::new(stream);
    let mut line = String::new();
    input.read_line(&mut line)?;
    let job: Job = serde_json::from_str(&line)?;
    // Never do with these rights what does not need them
    if !matches!(job, Job::Drive { .. }) {
        bail!("only drives are erased with administrator rights");
    }
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    std::thread::spawn(move || {
        // Any message, or the app going away, means stop
        let _ = input.read_line(&mut String::new());
        flag.store(true, Ordering::Relaxed);
    });
    let result = crate::run(&job, &mut |p| { let _ = send(&mut out, &Event::Progress(p)); }, &cancel);
    let last = match result {
        Ok(outcome) => Event::Done { outcome },
        Err(e) => Event::Failed { message: format!("{e:#}") },
    };
    send(&mut out, &last)?;
    Ok(())
}

pub fn run_elevated(job: &Job, sink: Sink, cancel: &AtomicBool) -> Result<Outcome> {
    if platform::is_admin() {
        return crate::run(job, sink, cancel);
    }
    let token: String = crate::raw::seed()?.iter().map(|b| format!("{b:02x}")).collect();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let args = [FLAG.to_string(), listener.local_addr()?.port().to_string(), token.clone()];
    let mut child = platform::spawn_elevated(&args)?;
    converse(&listener, &token, job, sink, cancel, &mut || Ok(child.try_wait()?.is_some()))
}

/// The app's end of the conversation. `gone` reports whether the helper ended.
pub fn converse(
    listener: &TcpListener, token: &str, job: &Job, sink: Sink, cancel: &AtomicBool,
    gone: &mut dyn FnMut() -> Result<bool>,
) -> Result<Outcome> {
    listener.set_nonblocking(true)?;
    let mut reader = loop {
        match listener.accept() {
            Ok((s, _)) => {
                s.set_nonblocking(false)?;
                // macOS refuses this once the other end has closed, and then no
                // read can block anyway, so a failure here is harmless
                let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
                let mut r = BufReader::new(s);
                let mut hello = String::new();
                // Some other program knocking on the port is ignored
                if r.read_line(&mut hello).is_ok() && hello.trim_end() == token {
                    break r;
                }
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                if gone()? {
                    bail!("Administrator rights were not given. Nothing was erased.");
                }
                if cancelled(cancel) {
                    return Ok(Outcome { cancelled: true, ..Default::default() });
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(e) => return Err(e.into()),
        }
    };
    let mut w = reader.get_ref().try_clone()?;
    // If the helper is already gone, reading below says so more clearly
    let _ = send(&mut w, job);
    let _ = reader.get_ref().set_read_timeout(Some(Duration::from_millis(200)));
    let mut line = Vec::new();
    let mut told = false;
    loop {
        if cancelled(cancel) && !told {
            let _ = w.write_all(b"cancel\n");
            told = true;
        }
        match reader.read_until(b'\n', &mut line) {
            Ok(_) if line.ends_with(b"\n") => {
                let ev = serde_json::from_slice(&line).context("The helper sent something unreadable")?;
                line.clear();
                match ev {
                    Event::Progress(p) => sink(p),
                    Event::Done { outcome } => return Ok(outcome),
                    Event::Failed { message } => bail!(message),
                }
            }
            // A timeout keeps the part of the line read so far
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            _ => bail!(CUT_SHORT),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Drive, Method, Progress};

    fn job() -> Job {
        Job::Drive { drive: Drive { path: "no-such-drive".into(), ..Default::default() }, method: Method::Zero }
    }
    /// Plays the helper with a script instead of an eraser.
    fn talk(script: impl FnOnce(TcpStream) + Send + 'static, cancel: bool) -> (Result<Outcome>, usize) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let h = std::thread::spawn(move || script(TcpStream::connect(addr).unwrap()));
        let mut n = 0;
        let r = converse(&l, "tok", &job(), &mut |_| n += 1, &AtomicBool::new(cancel), &mut || Ok(false));
        h.join().unwrap();
        (r, n)
    }

    #[test]
    fn progress_and_result_come_through() {
        let (r, n) = talk(|mut s| {
            s.write_all(b"tok\n").unwrap();
            send(&mut s, &Event::Progress(Progress::default())).unwrap();
            send(&mut s, &Event::Done { outcome: Outcome { items: 1, ..Default::default() } }).unwrap();
        }, false);
        assert_eq!((r.unwrap().items, n), (1, 1));
    }
    #[test]
    fn a_helper_that_dies_is_an_error() {
        let (r, _) = talk(|mut s| {
            s.write_all(b"tok\n").unwrap();
            // Take the job, then vanish
            BufReader::new(&s).read_line(&mut String::new()).unwrap();
        }, false);
        assert!(r.unwrap_err().to_string().contains("partly"));
    }
    #[test]
    fn refusing_the_prompt_is_reported() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let r = converse(&l, "tok", &job(), &mut |_| {}, &AtomicBool::new(false), &mut || Ok(true));
        assert!(r.unwrap_err().to_string().contains("not given"));
    }
}
