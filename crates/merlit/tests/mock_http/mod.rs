//! Test doubles for the network: a `Transport` that answers from a queue, a clock that moves only
//! when the client sleeps, and a local HTTP/1.1 server for the binary (never the real network).

#![allow(dead_code)]

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use merlit_cli::net::{Clock, Request, Response, Transport};

/// A 200 answer with `body` and `headers`.
pub fn ok(body: &str, headers: &[(&str, &str)]) -> Result<Response, String> {
    Ok(Response {
        status: 200,
        reason: "OK".into(),
        headers: headers.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        body: body.as_bytes().to_vec(),
    })
}

/// An HTTP error answer (empty body).
pub fn status(code: u16, headers: &[(&str, &str)]) -> Result<Response, String> {
    Ok(Response {
        status: code,
        reason: "error".into(),
        headers: headers.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        body: Vec::new(),
    })
}

/// Answers the queued responses in order and records every request.
#[derive(Default)]
pub struct Queue {
    answers: Mutex<VecDeque<Result<Response, String>>>,
    pub seen: Mutex<Vec<Request>>,
}

impl Queue {
    pub fn new(answers: Vec<Result<Response, String>>) -> Arc<Queue> {
        Arc::new(Queue { answers: Mutex::new(answers.into()), seen: Mutex::new(Vec::new()) })
    }
    pub fn urls(&self) -> Vec<String> {
        self.seen.lock().unwrap().iter().map(|r| r.url.clone()).collect()
    }
    /// The request headers of request `i`, names lower-cased.
    pub fn headers(&self, i: usize) -> Vec<(String, String)> {
        self.seen.lock().unwrap()[i].headers.iter().map(|(k, v)| (k.to_lowercase(), v.clone())).collect()
    }
    pub fn header(&self, i: usize, name: &str) -> Option<String> {
        self.headers(i).into_iter().find(|(k, _)| k == name).map(|(_, v)| v)
    }
    pub fn count(&self) -> usize {
        self.seen.lock().unwrap().len()
    }
}

impl Transport for Queue {
    fn get(&self, request: &Request, _timeout: Duration) -> Result<Response, String> {
        self.seen.lock().unwrap().push(request.clone());
        self.answers.lock().unwrap().pop_front().unwrap_or_else(|| panic!("unexpected request {}", request.url))
    }
}

/// Monotonic and wall clocks that only move when the client sleeps (or a test moves them).
pub struct FakeClock {
    pub t: Mutex<f64>,
    pub wall: Mutex<f64>,
    pub slept: Mutex<Vec<f64>>,
}

impl FakeClock {
    pub fn new() -> Arc<FakeClock> {
        Arc::new(FakeClock { t: Mutex::new(100.0), wall: Mutex::new(1_800_000_000.0), slept: Mutex::new(Vec::new()) })
    }
    pub fn slept(&self) -> Vec<f64> {
        self.slept.lock().unwrap().clone()
    }
    pub fn advance_wall(&self, seconds: f64) {
        *self.wall.lock().unwrap() += seconds;
    }
}

impl Clock for FakeClock {
    fn monotonic(&self) -> f64 {
        *self.t.lock().unwrap()
    }
    fn now(&self) -> f64 {
        *self.wall.lock().unwrap()
    }
    fn sleep(&self, seconds: f64) {
        self.slept.lock().unwrap().push((seconds * 1e6).round() / 1e6);
        *self.t.lock().unwrap() += seconds;
    }
}

/// One canned answer of the mock server.
pub struct Canned {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

pub fn canned(status: u16, headers: &[(&str, &str)], body: &str) -> Canned {
    Canned {
        status,
        headers: headers.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        body: body.to_string(),
    }
}

/// What the mock server received: the request line and the headers (names lower-cased).
#[derive(Debug, Clone)]
pub struct Received {
    pub line: String,
    pub headers: Vec<(String, String)>,
}

impl Received {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
}

/// A local HTTP/1.1 server answering `answers` in order, one connection each.
pub struct Server {
    pub root: String,
    pub received: Arc<Mutex<Vec<Received>>>,
}

pub fn serve(answers: Vec<Canned>) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let root = format!("http://{}", listener.local_addr().unwrap());
    let received = Arc::new(Mutex::new(Vec::new()));
    let log = received.clone();
    std::thread::spawn(move || {
        for answer in answers {
            let Ok((stream, _)) = listener.accept() else { return };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let mut headers = Vec::new();
            loop {
                let mut h = String::new();
                if reader.read_line(&mut h).unwrap() == 0 || h == "\r\n" {
                    break;
                }
                if let Some((k, v)) = h.trim_end().split_once(':') {
                    headers.push((k.trim().to_lowercase(), v.trim().to_string()));
                }
            }
            log.lock().unwrap().push(Received { line: line.trim_end().to_string(), headers });
            let mut out = stream;
            let mut text = format!("HTTP/1.1 {} X\r\n", answer.status);
            for (k, v) in &answer.headers {
                text.push_str(&format!("{k}: {v}\r\n"));
            }
            text.push_str(&format!(
                "Content-Length: {}\r\nConnection: close\r\n\r\n{}",
                answer.body.len(),
                answer.body
            ));
            out.write_all(text.as_bytes()).unwrap();
            out.flush().unwrap();
        }
    });
    Server { root, received }
}
