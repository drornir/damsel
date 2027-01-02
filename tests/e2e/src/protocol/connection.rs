//! A connection on which we see and send every byte.

use std::{
    io::{self, ErrorKind, Read, Write},
    net::TcpStream,
    time::Duration,
};

use super::{bytes::HEADER, cases::Ending, ending, inspect::Inspector};
use crate::{TIMEOUT, dimse::send_at_once};

/// How long to wait before we say that the PACS doesn't answer. Some never do, so this is
/// shorter than elsewhere.
pub const PATIENCE: Duration = match TIMEOUT.as_secs() {
    0..5 => TIMEOUT,
    _ => Duration::from_secs(5),
};

/// How long the PACS has to leave the connection open. One that closes does it at once.
const STAYS_OPEN: Duration = Duration::from_millis(if cfg!(test) { 100 } else { 500 });

/// More than any PDU that a PACS may send us.
const LONGEST: usize = 1 << 20;

pub struct Connection {
    stream: TcpStream,
    pub inspector: Inspector,
    /// The A-ASSOCIATE-RQ that we sent, if we did.
    pub request: Vec<u8>,
}

impl Connection {
    /// `maximum` is the one that we announce.
    pub fn new(stream: TcpStream, maximum: u32) -> io::Result<Self> {
        stream.set_read_timeout(Some(PATIENCE))?;
        stream.set_write_timeout(Some(PATIENCE))?;
        send_at_once(&stream);
        Ok(Self {
            stream,
            inspector: Inspector::new(maximum),
            request: Vec::new(),
        })
    }

    /// The PACS may close before it has read everything, and may have said why. So an error
    /// doesn't count, and what we read next tells how it ended.
    pub fn send(&mut self, bytes: &[u8]) {
        let _ = self.stream.write_all(bytes);
    }

    /// Checks that the PACS neither says anything for a while nor closes the connection.
    pub fn stays_open(&mut self) -> Result<(), Ending> {
        let wait_at_most = |stream: &TcpStream, time| {
            let result = stream.set_read_timeout(Some(time));
            result.map_err(|_| Ending::Closed)
        };
        wait_at_most(&self.stream, STAYS_OPEN)?;
        match self.read() {
            Ok(pdu) => Err(ending(&pdu)),
            Err(Ending::Silent) => wait_at_most(&self.stream, PATIENCE),
            Err(ending) => Err(ending),
        }
    }

    /// Reads a whole PDU, or says how the connection ended instead.
    pub fn read(&mut self) -> Result<Vec<u8>, Ending> {
        let mut pdu = vec![0; HEADER];
        self.fill(&mut pdu)?;
        let length = u32::from_be_bytes([pdu[2], pdu[3], pdu[4], pdu[5]]);
        let length = usize::try_from(length).unwrap_or(usize::MAX);
        if length > LONGEST {
            return Err(Ending::Nonsense);
        }
        pdu.resize(HEADER + length, 0);
        self.fill(&mut pdu[HEADER..])?;
        self.inspector.pdu(&pdu, &self.request);
        Ok(pdu)
    }

    fn fill(&mut self, bytes: &mut [u8]) -> Result<(), Ending> {
        self.stream
            .read_exact(bytes)
            .map_err(|error| match error.kind() {
                ErrorKind::WouldBlock | ErrorKind::TimedOut => Ending::Silent,
                _ => Ending::Closed,
            })
    }
}
