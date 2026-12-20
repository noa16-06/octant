//! Answers the app over the socket.

use std::io::BufReader;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use anyhow::{bail, Context, Result};
use octant_core::profile::MouseId;
use octant_ipc::{receive, send, socket_path, Request, Response};

use crate::brain::Brain;

pub fn lock(brain: &Mutex<Brain>) -> MutexGuard<'_, Brain> {
    brain.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Opens the socket, which also makes sure that Octant runs only once.
pub fn bind() -> Result<UnixListener> {
    let path = socket_path()?;
    if UnixStream::connect(&path).is_ok() {
        bail!("Octant is already running");
    }
    let _ = std::fs::remove_file(&path);
    UnixListener::bind(&path).with_context(|| format!("cannot open {}", path.display()))
}

pub fn serve(listener: UnixListener, brain: Arc<Mutex<Brain>>) {
    for stream in listener.incoming().flatten() {
        let brain = brain.clone();
        std::thread::spawn(move || {
            // An error only means that this app is gone or speaks nonsense.
            let _ = talk(stream, &brain);
        });
    }
}

fn talk(stream: UnixStream, brain: &Mutex<Brain>) -> Result<()> {
    let mut output = stream.try_clone()?;
    let mut input = BufReader::new(stream);
    while let Some(request) = receive::<Request>(&mut input)? {
        let response = match request {
            Request::Mice => Response::Mice(
                octant_input::mice()
                    .into_iter()
                    .map(|m| MouseId {
                        name: m.name,
                        vendor: m.vendor,
                        product: m.product,
                    })
                    .collect(),
            ),
            request => lock(brain).answer(request),
        };
        send(&mut output, &response)?;
    }
    Ok(())
}
