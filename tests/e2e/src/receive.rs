//! Takes the images that the PACS sends to us, after we asked for them with C-MOVE.

use std::{
    net::{SocketAddr, TcpListener, TcpStream},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        mpsc::{self, Sender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use dicom_core::{DataElement, PrimitiveValue, VR};
use dicom_dictionary_std::tags;
use dicom_encoding::transfer_syntax::TransferSyntaxIndex;
use dicom_object::InMemDicomObject;
use dicom_transfer_syntax_registry::TransferSyntaxRegistry;
use dicom_ul::{ServerAssociation, ServerAssociationOptions};
use snafu::{OptionExt, ResultExt, ensure};

use crate::{
    TIMEOUT, charset,
    dimse::{Channel, Command, association_error, number, send_at_once},
    error::{Error, ListenSnafu, ProtocolSnafu},
    pacs::Pacs,
};

/// How long to wait for the PACS to close its associations once it says that it has
/// sent everything.
const GRACE: Duration = Duration::from_secs(1);

/// Between two looks at whether someone connects.
const PAUSE: Duration = Duration::from_millis(2);

const DOING: &str = "sending us images";

/// Listens until it is dropped.
pub struct Receiver {
    pub addr: SocketAddr,
    shared: Arc<Shared>,
    listening: Option<JoinHandle<()>>,
}

impl Drop for Receiver {
    /// Returns once the port is free.
    fn drop(&mut self) {
        self.shared.lock().is_done = true;
        if let Some(listening) = self.listening.take() {
            let _ = listening.join();
        }
    }
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    closed: Condvar,
}

#[derive(Default)]
struct State {
    arrivals: Arrivals,
    open_connections: usize,
    /// Whether to take no more connections.
    is_done: bool,
    /// When the PACS last connected or sent an image.
    last_active: Option<Instant>,
    /// Who takes new connections instead of us.
    raw: Option<Sender<TcpStream>>,
}

/// The new connections, for as long as it lives.
pub struct Raw<'a> {
    shared: &'a Shared,
    sockets: mpsc::Receiver<TcpStream>,
}

impl Raw<'_> {
    /// The next connection, or `None` if there is none in this time.
    pub fn next(&self, within: Duration) -> Option<TcpStream> {
        self.sockets.recv_timeout(within).ok()
    }
}

impl Drop for Raw<'_> {
    fn drop(&mut self) {
        self.shared.lock().raw = None;
    }
}

#[derive(Default)]
pub struct Arrivals {
    pub images: Vec<Arrived>,
    /// What went wrong while the PACS was sending.
    pub errors: Vec<Error>,
}

/// An image as the PACS sent it.
pub struct Arrived {
    pub instance_uid: String,
    pub sop_class: String,
    pub transfer_syntax: String,
    bytes: Vec<u8>,
}

impl Arrived {
    /// Whether the PACS sent it without compression.
    pub fn is_uncompressed(&self) -> bool {
        TransferSyntaxRegistry
            .get(&self.transfer_syntax)
            .is_some_and(|syntax| !syntax.is_encapsulated_pixel_data())
    }

    pub fn decode(&self, pacs: &Pacs) -> Result<InMemDicomObject, Error> {
        let doing = format!("sending us image {:?}", self.instance_uid);
        let syntax = TransferSyntaxRegistry
            .get(&self.transfer_syntax)
            .context(ProtocolSnafu {
                called_ae: &pacs.called_ae,
                doing: &doing,
                problem: "we don't know the transfer syntax",
            })?;
        charset::decode(&self.bytes, syntax, pacs, &doing)
    }
}

impl Receiver {
    /// `addr` is a host:port that the PACS reaches as the move destination with our AE
    /// title.
    pub fn listen(pacs: &Pacs, addr: &str) -> Result<Self, Error> {
        let listener = TcpListener::bind(addr).context(ListenSnafu { addr })?;
        // Connecting to ourselves could wake up the thread as well, but fails when the system
        // has no ports left.
        listener
            .set_nonblocking(true)
            .context(ListenSnafu { addr })?;
        let addr = listener.local_addr().context(ListenSnafu { addr })?;
        let shared = Arc::<Shared>::default();
        let (pacs, accepted) = (pacs.clone(), shared.clone());
        let listening = thread::spawn(move || {
            while !accepted.lock().is_done {
                let Ok((socket, _)) = listener.accept() else {
                    thread::sleep(PAUSE);
                    continue;
                };
                // On some systems it is like the listener.
                if socket.set_nonblocking(false).is_err() {
                    continue;
                }
                let raw = accepted.lock().raw.clone();
                if let Some(raw) = raw {
                    // Whoever wanted it may be gone by now, and then it just closes.
                    let _ = raw.send(socket);
                    continue;
                }
                send_at_once(&socket);
                accepted.connected();
                let (pacs, shared) = (pacs.clone(), accepted.clone());
                thread::spawn(move || serve(&pacs, socket, &shared));
            }
        });
        Ok(Self {
            addr,
            shared,
            listening: Some(listening),
        })
    }

    /// Hands over every new connection as it is.
    pub fn raw(&self) -> Raw<'_> {
        let (sender, sockets) = mpsc::channel();
        self.shared.lock().raw = Some(sender);
        Raw {
            shared: &self.shared,
            sockets,
        }
    }

    /// When the PACS last connected or sent an image, if it ever did.
    pub fn last_active(&self) -> Option<Instant> {
        self.shared.lock().last_active
    }

    /// Everything that came since the last call. Call it after the PACS says that it
    /// has sent everything.
    pub fn take(&self) -> Arrivals {
        let (mut state, _) = self
            .shared
            .closed
            .wait_timeout_while(self.shared.lock(), GRACE, |state| {
                state.open_connections > 0
            })
            .unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut state.arrivals)
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn connected(&self) {
        let mut state = self.lock();
        state.open_connections += 1;
        state.last_active = Some(Instant::now());
    }

    fn arrived(&self, image: Arrived) {
        let mut state = self.lock();
        state.arrivals.images.push(image);
        state.last_active = Some(Instant::now());
    }

    fn disconnected(&self, error: Option<Error>) {
        let mut state = self.lock();
        state.open_connections -= 1;
        state.arrivals.errors.extend(error);
        self.closed.notify_all();
    }
}

fn serve(pacs: &Pacs, socket: TcpStream, shared: &Shared) {
    let association = ServerAssociationOptions::new()
        .accept_called_ae_title()
        .ae_title(&pacs.calling_ae)
        // Any SOP class, and the first transfer syntax that dicom-rs can read.
        .promiscuous(true)
        .read_timeout(TIMEOUT)
        .write_timeout(TIMEOUT)
        .establish(socket)
        .map_err(|source| association_error(pacs, "opening an association with us", source));
    let mut channel = match association {
        Ok(association) => Channel::new(pacs, association),
        Err(error) => return shared.disconnected(Some(error)),
    };
    match receive_images(pacs, &mut channel, shared) {
        Ok(()) => {
            shared.disconnected(None);
            // When we close first, Docker Desktop on macOS drops some of the PACS's next
            // connections to us.
            channel.wait_for_close();
        }
        Err(error) => {
            channel.abort();
            shared.disconnected(Some(error));
        }
    }
}

/// Returns once the association is released.
fn receive_images(
    pacs: &Pacs,
    channel: &mut Channel<ServerAssociation<TcpStream>>,
    shared: &Shared,
) -> Result<(), Error> {
    loop {
        match channel.receive_command(DOING) {
            Ok(Some((context_id, command))) => {
                receive_image(pacs, channel, context_id, &command, shared)?;
            }
            Ok(None) => return channel.accept_release("releasing its association with us"),
            // It may keep the association for the next time we ask for images.
            Err(Error::Timeout { .. }) => {}
            Err(error) => return Err(error),
        }
    }
}

fn receive_image(
    pacs: &Pacs,
    channel: &mut Channel<ServerAssociation<TcpStream>>,
    context_id: u8,
    command: &Command,
    shared: &Shared,
) -> Result<(), Error> {
    let called_ae = &pacs.called_ae;
    let protocol = |problem| ProtocolSnafu {
        called_ae,
        doing: DOING,
        problem,
    };
    ensure!(
        command.number(tags::COMMAND_FIELD) == Some(0x0001), // C-STORE-RQ
        protocol("it sent something else than an image")
    );
    let uid = |tag| command.text(tag).unwrap_or_default();
    let instance_uid = uid(tags::AFFECTED_SOP_INSTANCE_UID);
    let dataset = channel.receive_dataset(&format!("sending us image {instance_uid:?}"))?;
    let transfer_syntax = channel
        .association()
        .presentation_contexts()
        .iter()
        .find(|context| context.id == context_id)
        .context(protocol(
            "it used a presentation context that it didn't propose",
        ))?
        .transfer_syntax
        .clone();
    // Before the reply, because the PACS may end the move as soon as it has that.
    shared.arrived(Arrived {
        instance_uid: instance_uid.clone(),
        sop_class: uid(tags::AFFECTED_SOP_CLASS_UID),
        transfer_syntax,
        bytes: dataset.bytes,
    });

    let text = |tag, value: &str| DataElement::new(tag, VR::UI, PrimitiveValue::from(value));
    let message_id = command.number(tags::MESSAGE_ID).unwrap_or_default();
    channel.send_command(
        context_id,
        [
            text(
                tags::AFFECTED_SOP_CLASS_UID,
                &uid(tags::AFFECTED_SOP_CLASS_UID),
            ),
            number(tags::COMMAND_FIELD, 0x8001), // C-STORE-RSP
            number(tags::MESSAGE_ID_BEING_RESPONDED_TO, message_id),
            number(tags::COMMAND_DATA_SET_TYPE, 0x0101), // no dataset
            number(tags::STATUS, 0),
            text(tags::AFFECTED_SOP_INSTANCE_UID, &instance_uid),
        ],
        DOING,
    )
}
