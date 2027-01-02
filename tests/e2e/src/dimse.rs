//! Associations with the PACS, and the messages on them.

use std::{
    collections::VecDeque,
    error::Error as StdError,
    io::{self, Write},
    iter,
    net::TcpStream,
};

use dicom_core::{DataElement, PrimitiveValue, Tag, VR};
use dicom_dictionary_std::{tags, uids};
use dicom_encoding::TransferSyntax;
use dicom_object::InMemDicomObject;
use dicom_ul::{
    ClientAssociation, ClientAssociationOptions, Pdu,
    association::{self, SyncAssociation},
    pdu::{PDataValue, PDataValueType, UserVariableItem},
};
use snafu::{OptionExt, ResultExt, ensure};

use crate::{
    TIMEOUT,
    charset::{self, IMPLICIT_VR_LITTLE_ENDIAN},
    error::{AbortedSnafu, EncodeSnafu, Error, ProtocolSnafu, ReadReplySnafu, TimeoutSnafu},
    find::vr,
    pacs::Pacs,
};

/// Reads and writes whole commands and datasets on an association that either side
/// opened.
pub struct Channel<'a, A> {
    pacs: &'a Pacs,
    association: A,
    /// Received, but not read yet.
    fragments: VecDeque<PDataValue>,
}

/// A whole command or dataset.
pub struct Part {
    pub presentation_context_id: u8,
    pub bytes: Vec<u8>,
}

/// An association that we opened.
pub struct Association<'a> {
    channel: Channel<'a, ClientAssociation<TcpStream>>,
    /// Of the last request.
    message_id: u16,
}

/// A request for one of the SOP classes of an association, with a dataset in one of its
/// transfer syntaxes.
pub struct Request<'a> {
    pub sop_class: &'a str,
    pub transfer_syntax: &'a TransferSyntax,
    pub command_field: u16,
    /// What is specific to this kind of request.
    pub command: &'a [(Tag, &'a str)],
    pub dataset: &'a InMemDicomObject,
}

pub struct Reply {
    pub status: u16,
    pub command: Command,
    pub dataset: Option<InMemDicomObject>,
}

/// Opens an association for a single SOP class, and releases it once `talk` is done.
pub fn associate<T>(
    pacs: &Pacs,
    sop_class: &str,
    talk: impl FnOnce(&mut Association) -> Result<T, Error>,
) -> Result<T, Error> {
    // The one transfer syntax that every PACS has to support.
    associate_for(pacs, &[(sop_class, uids::IMPLICIT_VR_LITTLE_ENDIAN)], talk)
}

/// Opens an association for several pairs of a SOP class and a transfer syntax. The
/// PACS may turn down some of them.
pub fn associate_for<T>(
    pacs: &Pacs,
    contexts: &[(&str, &str)],
    talk: impl FnOnce(&mut Association) -> Result<T, Error>,
) -> Result<T, Error> {
    let options = ClientAssociationOptions::new()
        .calling_ae_title(&pacs.calling_ae)
        .called_ae_title(&pacs.called_ae);
    let mut inner = contexts
        .iter()
        .fold(options, |options, &(sop_class, transfer_syntax)| {
            options.with_presentation_context(sop_class, vec![transfer_syntax])
        })
        .connection_timeout(TIMEOUT)
        .read_timeout(TIMEOUT)
        .write_timeout(TIMEOUT)
        .establish(&pacs.addr)
        .map_err(|source| {
            let mut sop_classes: Vec<_> = contexts.iter().map(|&(class, _)| class).collect();
            sop_classes.dedup();
            match sop_classes[..] {
                [sop_class] => opening_error(pacs, sop_class, source),
                _ => opening_error(pacs, &format!("{} SOP classes", sop_classes.len()), source),
            }
        })?;
    send_at_once(inner.inner_stream());
    let mut association = Association {
        channel: Channel::new(pacs, inner),
        message_id: 0,
    };
    match talk(&mut association) {
        Ok(result) => {
            let released = association.channel.association.release();
            released
                .map_err(|source| association_error(pacs, "releasing the association", source))?;
            Ok(result)
        }
        Err(error) => {
            // The association is in an unknown state, so it can't be released.
            association.channel.abort();
            Err(error)
        }
    }
}

/// Otherwise the system holds the last part of a message back until the other side has
/// confirmed the one before, and Linux takes 40 ms for that. The PACS would look slow.
pub fn send_at_once(stream: &TcpStream) {
    // If it fails, it is only slower.
    let _ = stream.set_nodelay(true);
}

/// What the PACS says about its own software.
#[derive(Debug, Default)]
pub struct Identity {
    pub class_uid: Option<String>,
    pub version_name: Option<String>,
}

/// Asks for an association and nothing more, which every PACS must allow.
pub fn identify(pacs: &Pacs) -> Result<Identity, Error> {
    associate(pacs, uids::VERIFICATION, |association| {
        let mut identity = Identity::default();
        let value = |value: &str| Some(value.trim_end_matches([' ', '\0']).to_owned());
        for item in association.channel.association.user_variables() {
            match item {
                UserVariableItem::ImplementationClassUID(uid) => identity.class_uid = value(uid),
                UserVariableItem::ImplementationVersionName(name) => {
                    identity.version_name = value(name);
                }
                _ => {}
            }
        }
        Ok(identity)
    })
}

impl Association<'_> {
    /// Whether the PACS takes this SOP class in this transfer syntax.
    pub fn accepts(&self, sop_class: &str, transfer_syntax: &str) -> bool {
        self.context_id(sop_class, transfer_syntax).is_some()
    }

    fn context_id(&self, sop_class: &str, transfer_syntax: &str) -> Option<u8> {
        let mut contexts = self.channel.association.presentation_contexts().iter();
        contexts
            .find(|context| {
                context.abstract_syntax == sop_class && context.transfer_syntax == transfer_syntax
            })
            .map(|context| context.id)
    }

    pub fn send(&mut self, request: &Request, doing: &str) -> Result<(), Error> {
        self.send_watched(request, doing, &mut |_| {})
    }

    /// Calls `progress` with the percentage of the dataset that was sent, after every
    /// percent. The next part waits until it returns.
    pub fn send_watched(
        &mut self,
        request: &Request,
        doing: &str,
        progress: &mut dyn FnMut(usize),
    ) -> Result<(), Error> {
        let &Request {
            sop_class,
            transfer_syntax,
            command_field,
            command,
            dataset,
        } = request;
        self.message_id = self.message_id.wrapping_add(1);
        let text = |tag, value: &str| DataElement::new(tag, vr(tag), PrimitiveValue::from(value));
        let command = [
            text(tags::AFFECTED_SOP_CLASS_UID, sop_class),
            number(tags::COMMAND_FIELD, command_field),
            number(tags::MESSAGE_ID, self.message_id),
            number(tags::PRIORITY, 0),              // medium
            number(tags::COMMAND_DATA_SET_TYPE, 1), // a dataset follows
        ]
        .into_iter()
        .chain(command.iter().map(|&(tag, value)| text(tag, value)));
        let dataset = charset::encode(dataset, transfer_syntax, doing)?;

        let presentation_context_id =
            self.context_id(sop_class, transfer_syntax.uid())
                .context(ProtocolSnafu {
                    called_ae: &self.channel.pacs.called_ae,
                    doing,
                    problem: "it chose a transfer syntax that it wasn't offered",
                })?;
        self.channel
            .send_command(presentation_context_id, command, doing)?;
        let mut writer = self.channel.association.send_pdata(presentation_context_id);
        let mut write = || {
            let parts = dataset.chunks(dataset.len().div_ceil(100).max(1));
            for (percent, part) in (1..).zip(parts) {
                writer.write_all(part)?;
                // The writer still holds the end, so that is reported below.
                if percent < 100 {
                    progress(percent);
                }
            }
            Ok(())
        };
        write()
            .and_then(|()| writer.finish())
            .map_err(|source| send_error(self.channel.pacs, doing, source))?;
        progress(100);
        Ok(())
    }

    /// Receives one reply to the last request. Some requests get several.
    pub fn receive(&mut self, doing: &str) -> Result<Reply, Error> {
        let pacs = self.channel.pacs;
        let protocol = |problem| ProtocolSnafu {
            called_ae: &pacs.called_ae,
            doing,
            problem,
        };
        let (_, command) = self
            .channel
            .receive_command(doing)?
            .context(protocol("it released the association instead of replying"))?;
        ensure!(
            command.number(tags::MESSAGE_ID_BEING_RESPONDED_TO) == Some(self.message_id),
            protocol("it replied to another request")
        );
        let status = command
            .number(tags::STATUS)
            .context(protocol("it replied without a status"))?;
        let dataset = if command.has_dataset() {
            let part = self.channel.receive_dataset(doing)?;
            let syntax = &IMPLICIT_VR_LITTLE_ENDIAN;
            Some(charset::decode(&part.bytes, syntax, pacs, doing)?)
        } else {
            None
        };
        Ok(Reply {
            status,
            command,
            dataset,
        })
    }
}

pub struct Command(InMemDicomObject);

impl Command {
    pub fn number(&self, tag: Tag) -> Option<u16> {
        self.0.get(tag)?.to_int().ok()
    }

    pub fn text(&self, tag: Tag) -> Option<String> {
        charset::text(&self.0, tag)
    }

    /// Whether a dataset follows.
    pub fn has_dataset(&self) -> bool {
        self.number(tags::COMMAND_DATA_SET_TYPE)
            .is_some_and(|kind| kind != 0x0101)
    }
}

pub fn number(tag: Tag, value: u16) -> DataElement<InMemDicomObject> {
    DataElement::new(tag, VR::US, PrimitiveValue::from(value))
}

impl<'a, A: SyncAssociation<TcpStream>> Channel<'a, A> {
    pub fn new(pacs: &'a Pacs, association: A) -> Self {
        Self {
            pacs,
            association,
            fragments: VecDeque::new(),
        }
    }

    pub fn association(&self) -> &A {
        &self.association
    }

    pub fn send_command(
        &mut self,
        presentation_context_id: u8,
        command: impl IntoIterator<Item = DataElement<InMemDicomObject>>,
        doing: &str,
    ) -> Result<(), Error> {
        let mut data = Vec::new();
        InMemDicomObject::command_from_element_iter(command)
            .write_dataset_with_ts(&mut data, &IMPLICIT_VR_LITTLE_ENDIAN)
            .context(EncodeSnafu { doing })?;
        let command = PDataValue {
            presentation_context_id,
            value_type: PDataValueType::Command,
            is_last: true,
            data,
        };
        self.send(&Pdu::PData {
            data: vec![command],
        })
        .map_err(|source| association_error(self.pacs, doing, source))
    }

    fn send(&mut self, pdu: &Pdu) -> Result<(), association::Error> {
        SyncAssociation::send(&mut self.association, pdu)
    }

    /// Receives a command and the ID of its presentation context, or `None` if the
    /// PACS asks to release the association.
    pub fn receive_command(&mut self, doing: &str) -> Result<Option<(u8, Command)>, Error> {
        let Some(part) = self.receive(&PDataValueType::Command, doing)? else {
            return Ok(None);
        };
        let command =
            InMemDicomObject::read_dataset_with_ts(&part.bytes[..], &IMPLICIT_VR_LITTLE_ENDIAN)
                .context(ReadReplySnafu {
                    called_ae: &self.pacs.called_ae,
                    doing,
                })?;
        Ok(Some((part.presentation_context_id, Command(command))))
    }

    pub fn receive_dataset(&mut self, doing: &str) -> Result<Part, Error> {
        self.receive(&PDataValueType::Data, doing)?
            .context(ProtocolSnafu {
                called_ae: &self.pacs.called_ae,
                doing,
                problem: "it released the association instead of sending a dataset",
            })
    }

    /// Receives a whole command or dataset, which the PACS may have split up, or `None`
    /// if the PACS asks to release the association.
    fn receive(&mut self, part: &PDataValueType, doing: &str) -> Result<Option<Part>, Error> {
        let Pacs {
            called_ae, addr, ..
        } = self.pacs;
        let mut bytes = Vec::new();
        loop {
            let Some(fragment) = self.fragments.pop_front() else {
                let pdu = SyncAssociation::receive(&mut self.association)
                    .map_err(|source| association_error(self.pacs, doing, source))?;
                match pdu {
                    Pdu::PData { data } => self.fragments.extend(data),
                    Pdu::ReleaseRQ => return Ok(None),
                    Pdu::AbortRQ { source: reason } => {
                        return AbortedSnafu {
                            called_ae,
                            addr,
                            doing,
                            reason,
                        }
                        .fail();
                    }
                    _ => {
                        return ProtocolSnafu {
                            called_ae,
                            doing,
                            problem: "it sent something else than a command or a dataset",
                        }
                        .fail();
                    }
                }
                continue;
            };
            ensure!(
                fragment.value_type == *part,
                ProtocolSnafu {
                    called_ae,
                    doing,
                    problem: "a command or a dataset came where the other was due",
                }
            );
            bytes.extend(fragment.data);
            if fragment.is_last {
                return Ok(Some(Part {
                    presentation_context_id: fragment.presentation_context_id,
                    bytes,
                }));
            }
        }
    }

    /// Agrees to release the association.
    pub fn accept_release(&mut self, doing: &str) -> Result<(), Error> {
        self.send(&Pdu::ReleaseRP)
            .map_err(|source| association_error(self.pacs, doing, source))
    }

    /// Waits until the PACS closes the connection, which is up to whoever asked for the
    /// release (DICOM PS3.8, 9.2).
    pub fn wait_for_close(mut self) {
        let _ = SyncAssociation::receive(&mut self.association);
    }

    pub fn abort(self) {
        // Whatever made us abort is the error that matters.
        let _ = SyncAssociation::abort(self.association);
    }
}

fn opening_error(pacs: &Pacs, sop_class: &str, source: association::Error) -> Error {
    let called_ae = pacs.called_ae.clone();
    let addr = pacs.addr.clone();
    match source {
        association::Error::Connect { .. } | association::Error::ToAddress { .. } => {
            Error::Connect {
                called_ae,
                addr,
                source,
            }
        }
        association::Error::Rejected { .. }
        | association::Error::NoAcceptedPresentationContexts { .. } => Error::Rejected {
            called_ae,
            addr,
            calling_ae: pacs.calling_ae.clone(),
            sop_class: sop_class.to_owned(),
            source,
        },
        source => association_error(pacs, "opening the association", source),
    }
}

pub fn association_error(pacs: &Pacs, doing: &str, source: association::Error) -> Error {
    let called_ae = pacs.called_ae.clone();
    let addr = pacs.addr.clone();
    let doing = doing.to_owned();
    if let association::Error::UnexpectedPdu { pdu, .. } = &source {
        match &**pdu {
            Pdu::AbortRQ { source: reason } => {
                return Error::Aborted {
                    called_ae,
                    addr,
                    doing,
                    reason: reason.clone(),
                };
            }
            // The source would print the data, which may be about a patient.
            Pdu::PData { .. } => {
                return Error::Protocol {
                    called_ae,
                    doing,
                    problem: "it sent data that nobody was waiting for",
                };
            }
            _ => {}
        }
    }
    if is_timeout(&source) {
        return Error::Timeout {
            called_ae,
            addr,
            doing,
        };
    }
    Error::Association {
        called_ae,
        addr,
        doing,
        source,
    }
}

fn send_error(pacs: &Pacs, doing: &str, source: io::Error) -> Error {
    let Pacs {
        called_ae, addr, ..
    } = pacs;
    if is_timeout(&source) {
        return TimeoutSnafu {
            called_ae,
            addr,
            doing,
        }
        .build();
    }
    Error::Send {
        called_ae: called_ae.clone(),
        addr: addr.clone(),
        doing: doing.to_owned(),
        source,
    }
}

/// Whether a read or write hit the timeout that we set on the socket.
fn is_timeout(error: &(dyn StdError + 'static)) -> bool {
    iter::successors(Some(error), |&error| error.source())
        .filter_map(|error| error.downcast_ref::<io::Error>())
        .any(|error| {
            matches!(
                error.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
            )
        })
}
