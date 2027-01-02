//! Sends an image with C-STORE.

use std::{
    error::Error as StdError,
    io::{self, Write},
    iter,
    net::TcpStream,
};

use dicom_core::{DataElement, PrimitiveValue, VR};
use dicom_dictionary_std::{tags, uids};
use dicom_object::InMemDicomObject;
use dicom_transfer_syntax_registry::entries::IMPLICIT_VR_LITTLE_ENDIAN;
use dicom_ul::{
    ClientAssociation, ClientAssociationOptions, Pdu, association,
    pdu::{PDataValue, PDataValueType},
};
use snafu::{ResultExt, ensure};

use crate::{
    AbortedSnafu, EncodeSnafu, Error, NoStatusSnafu, Pacs, ReadReplySnafu, RefusedSnafu, TIMEOUT,
    TimeoutSnafu,
    image::{Image, SOP_CLASS},
};

/// Returns once the PACS has replied that it stored the image.
pub fn store(pacs: &Pacs, image: &Image) -> Result<(), Error> {
    let mut association = ClientAssociationOptions::new()
        .calling_ae_title(&pacs.calling_ae)
        .called_ae_title(&pacs.called_ae)
        // The one transfer syntax that every PACS has to support.
        .with_presentation_context(SOP_CLASS, vec![uids::IMPLICIT_VR_LITTLE_ENDIAN])
        .connection_timeout(TIMEOUT)
        .read_timeout(TIMEOUT)
        .write_timeout(TIMEOUT)
        .establish(&pacs.addr)
        .map_err(|source| association_error(pacs, "opening the association", source))?;

    let status = match exchange(&mut association, pacs, image) {
        Ok(status) => status,
        Err(error) => {
            // The association is in an unknown state, so it can't be released. The
            // first error is the one that matters.
            let _ = association.abort();
            return Err(error);
        }
    };
    let released = association.release();
    ensure!(
        status == 0,
        RefusedSnafu {
            instance_uid: &image.instance_uid,
            called_ae: &pacs.called_ae,
            status,
        }
    );
    released.map_err(|source| association_error(pacs, "releasing the association", source))
}

/// Sends the image and returns the status that the PACS replied with.
fn exchange(
    association: &mut ClientAssociation<TcpStream>,
    pacs: &Pacs,
    image: &Image,
) -> Result<u16, Error> {
    let instance_uid = &image.instance_uid;
    let encode = |object: &InMemDicomObject| {
        let mut bytes = Vec::new();
        object
            .write_dataset_with_ts(&mut bytes, &IMPLICIT_VR_LITTLE_ENDIAN.erased())
            .context(EncodeSnafu { instance_uid })?;
        Ok(bytes)
    };
    let command = encode(&store_request(instance_uid))?;
    let dataset = encode(&image.dataset)?;

    // We proposed a single context, and there is no association unless it was accepted.
    let presentation_context_id = association.presentation_contexts()[0].id;
    association
        .send(&Pdu::PData {
            data: vec![PDataValue {
                presentation_context_id,
                value_type: PDataValueType::Command,
                is_last: true,
                data: command,
            }],
        })
        .map_err(|source| association_error(pacs, "sending the C-STORE request", source))?;

    let mut writer = association.send_pdata(presentation_context_id);
    writer
        .write_all(&dataset)
        .and_then(|()| writer.finish())
        .map_err(|source| send_error(pacs, instance_uid, source))?;

    let reply = receive_command(association, pacs, instance_uid)?;
    InMemDicomObject::read_dataset_with_ts(&reply[..], &IMPLICIT_VR_LITTLE_ENDIAN.erased())
        .context(ReadReplySnafu {
            instance_uid,
            called_ae: &pacs.called_ae,
        })?
        .get(tags::STATUS)
        .and_then(|status| status.to_int().ok())
        .ok_or_else(|| no_status(pacs, instance_uid))
}

fn store_request(instance_uid: &str) -> InMemDicomObject {
    let uid = |tag, value: &str| DataElement::new(tag, VR::UI, PrimitiveValue::from(value));
    let number = |tag, value: u16| DataElement::new(tag, VR::US, PrimitiveValue::from(value));
    InMemDicomObject::command_from_element_iter([
        uid(tags::AFFECTED_SOP_CLASS_UID, SOP_CLASS),
        number(tags::COMMAND_FIELD, 0x0001), // C-STORE-RQ
        number(tags::MESSAGE_ID, 1),
        number(tags::PRIORITY, 0),              // medium
        number(tags::COMMAND_DATA_SET_TYPE, 1), // a dataset follows
        uid(tags::AFFECTED_SOP_INSTANCE_UID, instance_uid),
    ])
}

/// Receives one command, which the PACS may have split into fragments.
fn receive_command(
    association: &mut ClientAssociation<TcpStream>,
    pacs: &Pacs,
    instance_uid: &str,
) -> Result<Vec<u8>, Error> {
    let step = "waiting for the reply to C-STORE";
    let mut command = Vec::new();
    loop {
        let pdu = association
            .receive()
            .map_err(|source| association_error(pacs, step, source))?;
        match pdu {
            Pdu::PData { data } => {
                for fragment in data {
                    command.extend(fragment.data);
                    if fragment.is_last {
                        return Ok(command);
                    }
                }
            }
            Pdu::AbortRQ { source: reason } => {
                return AbortedSnafu {
                    called_ae: &pacs.called_ae,
                    addr: &pacs.addr,
                    step,
                    reason,
                }
                .fail();
            }
            _ => return Err(no_status(pacs, instance_uid)),
        }
    }
}

fn association_error(pacs: &Pacs, step: &'static str, source: association::Error) -> Error {
    let called_ae = pacs.called_ae.clone();
    let addr = pacs.addr.clone();
    if let association::Error::UnexpectedPdu { pdu, .. } = &source
        && let Pdu::AbortRQ { source: reason } = &**pdu
    {
        return Error::Aborted {
            called_ae,
            addr,
            step,
            reason: reason.clone(),
        };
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
            source,
        },
        source if is_timeout(&source) => Error::Timeout {
            called_ae,
            addr,
            step,
        },
        source => Error::Association {
            called_ae,
            addr,
            step,
            source,
        },
    }
}

fn send_error(pacs: &Pacs, instance_uid: &str, source: io::Error) -> Error {
    if is_timeout(&source) {
        return TimeoutSnafu {
            called_ae: &pacs.called_ae,
            addr: &pacs.addr,
            step: "sending the image",
        }
        .build();
    }
    Error::Send {
        instance_uid: instance_uid.to_owned(),
        called_ae: pacs.called_ae.clone(),
        addr: pacs.addr.clone(),
        source,
    }
}

fn no_status(pacs: &Pacs, instance_uid: &str) -> Error {
    NoStatusSnafu {
        instance_uid,
        called_ae: &pacs.called_ae,
    }
    .build()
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
