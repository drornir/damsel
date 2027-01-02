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
    ClientAssociation, ClientAssociationOptions, Pdu, association,
    pdu::{PDataValue, PDataValueType},
};
use snafu::{OptionExt, ResultExt, ensure};

use crate::{
    TIMEOUT,
    charset::{self, IMPLICIT_VR_LITTLE_ENDIAN},
    error::{AbortedSnafu, EncodeSnafu, Error, ProtocolSnafu, ReadReplySnafu, TimeoutSnafu},
    pacs::Pacs,
};

pub struct Association<'a> {
    pacs: &'a Pacs,
    /// If there are several, only how many.
    sop_class: String,
    inner: ClientAssociation<TcpStream>,
    /// Of the last request.
    message_id: u16,
    /// Received, but not read yet.
    fragments: VecDeque<PDataValue>,
}

pub struct Reply {
    pub status: u16,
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
    let mut sop_classes: Vec<_> = contexts.iter().map(|&(sop_class, _)| sop_class).collect();
    sop_classes.dedup();
    let sop_class = &match sop_classes[..] {
        [sop_class] => sop_class.to_owned(),
        _ => format!("{} SOP classes", sop_classes.len()),
    };
    let options = ClientAssociationOptions::new()
        .calling_ae_title(&pacs.calling_ae)
        .called_ae_title(&pacs.called_ae);
    let inner = contexts
        .iter()
        .fold(options, |options, &(sop_class, transfer_syntax)| {
            options.with_presentation_context(sop_class, vec![transfer_syntax])
        })
        .connection_timeout(TIMEOUT)
        .read_timeout(TIMEOUT)
        .write_timeout(TIMEOUT)
        .establish(&pacs.addr)
        .map_err(|source| association_error(pacs, sop_class, "opening the association", source))?;
    let mut association = Association {
        pacs,
        sop_class: sop_class.clone(),
        inner,
        message_id: 0,
        fragments: VecDeque::new(),
    };
    match talk(&mut association) {
        Ok(result) => {
            association.inner.release().map_err(|source| {
                association_error(pacs, sop_class, "releasing the association", source)
            })?;
            Ok(result)
        }
        Err(error) => {
            // The association is in an unknown state, so it can't be released. The
            // first error is the one that matters.
            let _ = association.inner.abort();
            Err(error)
        }
    }
}

impl Association<'_> {
    /// Whether the PACS takes this SOP class in this transfer syntax.
    pub fn accepts(&self, sop_class: &str, transfer_syntax: &str) -> bool {
        self.context_id(sop_class, transfer_syntax).is_some()
    }

    fn context_id(&self, sop_class: &str, transfer_syntax: &str) -> Option<u8> {
        let mut contexts = self.inner.presentation_contexts().iter();
        contexts
            .find(|context| {
                context.abstract_syntax == sop_class && context.transfer_syntax == transfer_syntax
            })
            .map(|context| context.id)
    }

    /// Sends a request on an association for a single SOP class. `command` holds what
    /// is specific to this kind of request.
    pub fn send(
        &mut self,
        command_field: u16,
        command: &[(Tag, &str)],
        dataset: &InMemDicomObject,
        doing: &str,
    ) -> Result<(), Error> {
        let sop_class = self.sop_class.clone();
        self.send_as(
            &sop_class,
            &IMPLICIT_VR_LITTLE_ENDIAN,
            command_field,
            command,
            dataset,
            doing,
        )
    }

    /// Sends a request for one of the SOP classes and transfer syntaxes of the
    /// association.
    pub fn send_as(
        &mut self,
        sop_class: &str,
        transfer_syntax: &TransferSyntax,
        command_field: u16,
        command: &[(Tag, &str)],
        dataset: &InMemDicomObject,
        doing: &str,
    ) -> Result<(), Error> {
        self.message_id = self.message_id.wrapping_add(1);
        let number = |tag, value: u16| DataElement::new(tag, VR::US, PrimitiveValue::from(value));
        let uid = |tag, value: &str| DataElement::new(tag, VR::UI, PrimitiveValue::from(value));
        let command = InMemDicomObject::command_from_element_iter(
            [
                uid(tags::AFFECTED_SOP_CLASS_UID, sop_class),
                number(tags::COMMAND_FIELD, command_field),
                number(tags::MESSAGE_ID, self.message_id),
                number(tags::PRIORITY, 0),              // medium
                number(tags::COMMAND_DATA_SET_TYPE, 1), // a dataset follows
            ]
            .into_iter()
            .chain(command.iter().map(|&(tag, value)| uid(tag, value))),
        );
        let mut data = Vec::new();
        command
            .write_dataset_with_ts(&mut data, &IMPLICIT_VR_LITTLE_ENDIAN)
            .context(EncodeSnafu { doing })?;
        let dataset = charset::encode(dataset, transfer_syntax, doing)?;

        let presentation_context_id =
            self.context_id(sop_class, transfer_syntax.uid())
                .context(ProtocolSnafu {
                    called_ae: &self.pacs.called_ae,
                    doing,
                    problem: "it chose a transfer syntax that it wasn't offered",
                })?;
        self.inner
            .send(&Pdu::PData {
                data: vec![PDataValue {
                    presentation_context_id,
                    value_type: PDataValueType::Command,
                    is_last: true,
                    data,
                }],
            })
            .map_err(|source| association_error(self.pacs, &self.sop_class, doing, source))?;
        let mut writer = self.inner.send_pdata(presentation_context_id);
        writer
            .write_all(&dataset)
            .and_then(|()| writer.finish())
            .map_err(|source| send_error(self.pacs, doing, source))
    }

    /// Receives one reply to the last request. Some requests get several.
    pub fn receive(&mut self, doing: &str) -> Result<Reply, Error> {
        let called_ae = &self.pacs.called_ae;
        let command = self.receive_part(&PDataValueType::Command, doing)?;
        let command =
            InMemDicomObject::read_dataset_with_ts(&command[..], &IMPLICIT_VR_LITTLE_ENDIAN)
                .context(ReadReplySnafu { called_ae, doing })?;
        let number = |tag| {
            command
                .get(tag)
                .and_then(|value| value.to_int::<u16>().ok())
        };

        ensure!(
            number(tags::MESSAGE_ID_BEING_RESPONDED_TO) == Some(self.message_id),
            ProtocolSnafu {
                called_ae,
                doing,
                problem: "it replied to another request",
            }
        );
        let Some(status) = number(tags::STATUS) else {
            return ProtocolSnafu {
                called_ae,
                doing,
                problem: "it replied without a status",
            }
            .fail();
        };
        let dataset = match number(tags::COMMAND_DATA_SET_TYPE) {
            None | Some(0x0101) => None,
            Some(_) => {
                let bytes = self.receive_part(&PDataValueType::Data, doing)?;
                Some(charset::decode(&bytes, self.pacs, doing)?)
            }
        };
        Ok(Reply { status, dataset })
    }

    /// Receives a whole command or dataset, which the PACS may have split up.
    fn receive_part(&mut self, part: &PDataValueType, doing: &str) -> Result<Vec<u8>, Error> {
        let Pacs {
            called_ae, addr, ..
        } = self.pacs;
        let mut bytes = Vec::new();
        loop {
            let Some(fragment) = self.fragments.pop_front() else {
                let pdu = self.inner.receive().map_err(|source| {
                    association_error(self.pacs, &self.sop_class, doing, source)
                })?;
                match pdu {
                    Pdu::PData { data } => self.fragments.extend(data),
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
                            problem: "it sent something else than a reply",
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
                return Ok(bytes);
            }
        }
    }
}

fn association_error(
    pacs: &Pacs,
    sop_class: &str,
    doing: &str,
    source: association::Error,
) -> Error {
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
        source if is_timeout(&source) => Error::Timeout {
            called_ae,
            addr,
            doing,
        },
        source => Error::Association {
            called_ae,
            addr,
            doing,
            source,
        },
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
