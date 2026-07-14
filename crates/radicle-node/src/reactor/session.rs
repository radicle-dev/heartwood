use std::fmt::Display;
use std::io::{self, Read, Write};
use std::net::SocketAddr;

use mio::net::TcpStream;

pub trait Session: Send + Read + Write {
    type Artifact: Display;

    /// Retrieve and clear the pending socket error (SO_ERROR).
    fn take_error(&self) -> io::Result<Option<io::Error>>;

    fn is_established(&self) -> bool {
        self.artifact().is_some()
    }

    fn artifact(&self) -> Option<Self::Artifact>;
}

impl Session for TcpStream {
    type Artifact = SocketAddr;

    fn take_error(&self) -> io::Result<Option<io::Error>> {
        TcpStream::take_error(self)
    }

    fn artifact(&self) -> Option<Self::Artifact> {
        self.peer_addr().ok()
    }
}
