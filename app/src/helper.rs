//! Talks to the helper program, which does everything that involves Proton.

use std::{
    collections::HashSet,
    io::{self, BufRead, BufReader, Write},
    path::Path,
    process::{Child, ChildStdin, Command, Stdio},
    sync::{Arc, Mutex},
    thread,
};

use futures::channel::mpsc::{UnboundedReceiver, unbounded};
use gpui_kit::SharedString;
use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize)]
pub struct Photo {
    pub uid: SharedString,
    pub name: SharedString,
    /// Local date, `2007-06-01`.
    pub day: SharedString,
    pub time: SharedString,
    pub video: bool,
    pub undated: bool,
}

#[derive(Clone, Deserialize)]
pub struct Album {
    pub uid: SharedString,
    pub name: SharedString,
    pub count: usize,
    pub cover: Option<SharedString>,
}

#[derive(Deserialize)]
#[serde(tag = "event", rename_all = "camelCase")]
pub enum Event {
    SignedOut,
    SignInUrl { url: String },
    Library { photos: Vec<Photo> },
    Albums { albums: Vec<Album> },
    Album { uid: SharedString, photos: HashSet<SharedString> },
    Thumb { uid: SharedString, path: Option<Arc<Path>> },
    Preview { uid: SharedString, path: Option<Arc<Path>> },
    /// The new dates make sense, and changing them begins.
    DatesAccepted,
    Status { text: SharedString },
    Done { text: SharedString, undo: bool },
    Error { text: SharedString },
}

pub struct Helper {
    stdin: ChildStdin,
    process: Arc<Mutex<Child>>,
}

impl Helper {
    pub fn start() -> io::Result<(Self, UnboundedReceiver<Event>)> {
        let program = std::env::current_exe()?
            .with_file_name(format!("gallery-helper{}", std::env::consts::EXE_SUFFIX));
        let mut command = Command::new(program);
        command.arg("serve").stdin(Stdio::piped()).stdout(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command.spawn()?;
        let stdin = child.stdin.take().expect("stdin is piped");
        let stdout = child.stdout.take().expect("stdout is piped");

        let process = Arc::new(Mutex::new(child));
        let running = process.clone();
        let (events, receiver) = unbounded();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                let event = serde_json::from_str(&line).unwrap_or_else(|error| Event::Error {
                    text: format!("Unexpected answer from the helper: {error}").into(),
                });
                if events.unbounded_send(event).is_err() {
                    break;
                }
            }
            let _ = running.lock().unwrap().wait();
        });
        Ok((Self { stdin, process }, receiver))
    }

    pub fn send(&mut self, request: Value) -> io::Result<()> {
        writeln!(self.stdin, "{request}")
    }

    /// The helper also stops when the app is gone, but not while macOS asks about the keychain.
    pub fn stop(&self) {
        let _ = self.process.lock().unwrap().kill();
    }
}
