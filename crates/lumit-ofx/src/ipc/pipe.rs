//! The duplex pipe, and length-prefixed frames on it.
//!
//! # In plain terms
//!
//! A pipe is a stream of bytes with no idea where one message ends and the next
//! begins, so every message goes out with its length in front of it: four bytes
//! saying how many follow, then that many bytes of `bincode`. A reader that
//! knows the length can wait for exactly the right amount and never guess.
//!
//! The length is checked against [`MAX_MESSAGE_BYTES`] before a single byte is
//! allocated for it. A broker that has gone wrong — or something else entirely
//! that has connected to the pipe — must not be able to make the host reserve a
//! gigabyte by claiming a gigabyte is coming. Pictures do not travel here
//! (they are in the ring), so the cap can be small enough to be obviously safe.
//!
//! **The name.** On Windows this is a named pipe (`\\.\pipe\…`); everywhere else
//! a Unix socket in the temporary directory. Either way it is a name the host
//! invents per broker and hands to the child on its command line.
//!
//! Why a pipe of its own rather than the child's standard input and output,
//! which would be free: the child loads somebody else's compiled code, and
//! third-party plugins print. One `printf` into standard output would land in
//! the middle of a message and desynchronise the protocol for good.

use std::io::{Read, Write};
use std::path::PathBuf;

use interprocess::local_socket::traits::{ListenerExt as _, Stream as _};
use interprocess::local_socket::{
    GenericFilePath, GenericNamespaced, Listener, ListenerOptions, Stream, ToFsName, ToNsName,
};
use serde::de::DeserializeOwned;
use serde::Serialize;
use thiserror::Error;

/// The largest control message either side will send or accept. Control traffic
/// is descriptors and parameter values, and the biggest thing that crosses is a
/// bundle's worth of descriptors. Sapphire's 291 effects come to about 22 MiB
/// in one message, so this leaves room for a bundle three times that size.
pub const MAX_MESSAGE_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum PipeError {
    #[error("the broker pipe failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("the broker sent a message this host cannot read: {0}")]
    Encoding(String),
    #[error("the broker announced a {0}-byte message, which is past the limit")]
    TooLarge(usize),
    #[error("the broker closed the pipe")]
    Closed,
}

/// The name of one broker's pipe, in the form the platform wants.
///
/// `identifier` is 128 bits of operating-system randomness in hex
/// ([`lumit_peer::Token`]). The programs best placed to work a name out are the
/// other brokers, each running somebody else's plugin code. A name nobody can
/// guess is most of the defence and costs nothing.
#[must_use]
pub fn pipe_name(identifier: &str) -> String {
    if cfg!(windows) {
        format!("lumit-ofx-{identifier}.pipe")
    } else {
        let mut path: PathBuf = std::env::temp_dir();
        path.push(format!("lumit-ofx-{identifier}.sock"));
        path.to_string_lossy().into_owned()
    }
}

/// Start listening on a name, before the child is spawned: a child that
/// connects to a name nobody is listening on gets an error, and the race is
/// avoided by never having it.
///
/// The name is **claimed, never cleared**: refusing a name that is already taken
/// is both safer and a better sign that something is wrong.
///
/// # Errors
///
/// [`PipeError::Io`] if the name cannot be claimed, including because something
/// is already there.
pub fn listen(name: &str) -> Result<Listener, PipeError> {
    let options = if cfg!(windows) {
        ListenerOptions::new().name(name.to_ns_name::<GenericNamespaced>()?)
    } else {
        ListenerOptions::new().name(name.to_fs_name::<GenericFilePath>()?)
    };
    Ok(options.create_sync()?)
}

pub fn accept(listener: &Listener) -> Result<Stream, PipeError> {
    Ok(listener.incoming().next().ok_or(PipeError::Closed)??)
}

use interprocess::local_socket::{RecvHalf, SendHalf};

#[must_use]
pub fn split(stream: Stream) -> (RecvHalf, SendHalf) {
    stream.split()
}

pub fn connect(name: &str) -> Result<Stream, PipeError> {
    let stream = if cfg!(windows) {
        Stream::connect(name.to_ns_name::<GenericNamespaced>()?)?
    } else {
        Stream::connect(name.to_fs_name::<GenericFilePath>()?)?
    };
    Ok(stream)
}

pub fn send<W: Write, M: Serialize>(writer: &mut W, message: &M) -> Result<(), PipeError> {
    let body =
        bincode::serialize(message).map_err(|error| PipeError::Encoding(error.to_string()))?;
    if body.len() > MAX_MESSAGE_BYTES {
        return Err(PipeError::TooLarge(body.len()));
    }
    let length = u32::try_from(body.len()).map_err(|_| PipeError::TooLarge(body.len()))?;
    writer.write_all(&length.to_le_bytes())?;
    writer.write_all(&body)?;
    writer.flush()?;
    Ok(())
}

pub fn recv<R: Read, M: DeserializeOwned>(reader: &mut R) -> Result<M, PipeError> {
    let mut prefix = [0_u8; 4];
    read_exact(reader, &mut prefix)?;
    let length = u32::from_le_bytes(prefix) as usize;
    if length > MAX_MESSAGE_BYTES {
        return Err(PipeError::TooLarge(length));
    }
    let mut body = vec![0_u8; length];
    read_exact(reader, &mut body)?;
    bincode::deserialize(&body).map_err(|error| PipeError::Encoding(error.to_string()))
}

/// `read_exact`, but an empty read is [`PipeError::Closed`] rather than an
/// `UnexpectedEof` the caller would have to unpick.
fn read_exact<R: Read>(reader: &mut R, buffer: &mut [u8]) -> Result<(), PipeError> {
    let mut filled = 0;
    while filled < buffer.len() {
        let Some(rest) = buffer.get_mut(filled..) else {
            return Err(PipeError::Closed);
        };
        match reader.read(rest) {
            Ok(0) => return Err(PipeError::Closed),
            Ok(count) => filled += count,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => return Err(PipeError::Io(error)),
        }
    }
    Ok(())
}

pub fn recv_host(receiver: &mut RecvHalf) -> Result<super::proto::HostMessage, PipeError> {
    let message = recv(receiver)?;
    #[cfg(unix)]
    let mut message = message;
    #[cfg(unix)]
    if let super::proto::HostMessage::RenderShared { handle, .. } = &mut message {
        *handle = Some(std::sync::Arc::new(receive_handle(receiver)?));
    }
    Ok(message)
}

#[cfg(unix)]
pub(super) fn send_handle(sender: &SendHalf, fd: &std::os::fd::OwnedFd) -> std::io::Result<()> {
    use rustix::net::{sendmsg, SendAncillaryBuffer, SendAncillaryMessage, SendFlags};
    use std::os::fd::AsFd;
    let SendHalf::UdSocket(socket) = sender;
    let mut space = [std::mem::MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
    let handles = [fd.as_fd()];
    let mut control = SendAncillaryBuffer::new(&mut space);
    let bytes = [std::io::IoSlice::new(&[1])];
    if !control.push(SendAncillaryMessage::ScmRights(&handles))
        || sendmsg(socket, &bytes, &mut control, SendFlags::empty())? != 1
    {
        return Err(std::io::ErrorKind::BrokenPipe.into());
    }
    Ok(())
}

#[cfg(unix)]
fn receive_handle(receiver: &RecvHalf) -> std::io::Result<std::os::fd::OwnedFd> {
    use rustix::net::{recvmsg, RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags};
    let RecvHalf::UdSocket(socket) = receiver;
    let mut space = [std::mem::MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
    let mut control = RecvAncillaryBuffer::new(&mut space);
    let mut byte = [0];
    let mut bytes = [std::io::IoSliceMut::new(&mut byte)];
    #[cfg(target_os = "linux")]
    let flags = RecvFlags::CMSG_CLOEXEC;
    #[cfg(not(target_os = "linux"))]
    let flags = RecvFlags::empty();
    let result = recvmsg(socket, &mut bytes, &mut control, flags)?;
    if result.bytes == 1 && byte == [1] && !result.flags.contains(rustix::net::ReturnFlags::CTRUNC)
    {
        for message in control.drain() {
            if let RecvAncillaryMessage::ScmRights(mut fds) = message {
                if let Some(fd) = fds.next() {
                    #[cfg(not(target_os = "linux"))]
                    rustix::io::fcntl_setfd(&fd, rustix::io::FdFlags::CLOEXEC)?;
                    return Ok(fd);
                }
            }
        }
    }
    Err(std::io::ErrorKind::InvalidData.into())
}
