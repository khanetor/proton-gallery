//! Talks to the helper program, which does everything that involves Proton.

use std::{
    collections::HashSet,
    io::{self, BufRead, BufReader, Write},
    path::Path,
    process::{ChildStdin, Command, Stdio},
    sync::Arc,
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
    Status { text: SharedString },
    Error { text: SharedString },
}

/// The helper quits by itself once this is dropped, because that closes its stdin.
pub struct Helper(ChildStdin);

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
            let _ = child.wait();
        });
        Ok((Self(stdin), receiver))
    }

    pub fn send(&mut self, request: Value) -> io::Result<()> {
        writeln!(self.0, "{request}")
    }
}
