//! Runs the check against fake PACSs, for the failures that a real one won't
//! produce on demand.

use std::{
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    thread::{self, JoinHandle},
};

use dicom_core::{DataElement, PrimitiveValue, VR};
use dicom_dictionary_std::tags;
use dicom_object::InMemDicomObject;
use dicom_transfer_syntax_registry::entries::IMPLICIT_VR_LITTLE_ENDIAN;
use dicom_ul::{
    Pdu, ServerAssociation, ServerAssociationOptions,
    pdu::{PDataValue, PDataValueType},
};

use super::*;

type Association = ServerAssociation<TcpStream>;

/// Takes one association, and hands it to `behave`.
fn fake_pacs(behave: impl FnOnce(Association) + Send + 'static) -> (String, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let thread = thread::spawn(move || {
        let (socket, _) = listener.accept().unwrap();
        let association = ServerAssociationOptions::new()
            .accept_any()
            .with_abstract_syntax(image::SOP_CLASS)
            .establish(socket)
            .unwrap();
        behave(association);
    });
    (addr, thread)
}

fn receive_image(association: &mut Association) {
    loop {
        let Pdu::PData { data } = association.receive().unwrap() else {
            panic!("expected the image");
        };
        if data
            .iter()
            .any(|value| value.value_type == PDataValueType::Data && value.is_last)
        {
            return;
        }
    }
}

/// Takes an image, replies with `status`, and expects to be released.
fn reply(status: u16) -> impl FnOnce(Association) + Send + 'static {
    move |mut association| {
        receive_image(&mut association);
        let mut data = Vec::new();
        InMemDicomObject::command_from_element_iter([
            DataElement::new(
                tags::COMMAND_FIELD,
                VR::US,
                PrimitiveValue::from(0x8001_u16),
            ),
            DataElement::new(tags::STATUS, VR::US, PrimitiveValue::from(status)),
        ])
        .write_dataset_with_ts(&mut data, &IMPLICIT_VR_LITTLE_ENDIAN.erased())
        .unwrap();
        association
            .send(&Pdu::PData {
                data: vec![PDataValue {
                    presentation_context_id: 1,
                    value_type: PDataValueType::Command,
                    is_last: true,
                    data,
                }],
            })
            .unwrap();
        assert_eq!(association.receive().unwrap(), Pdu::ReleaseRQ);
        association.send(&Pdu::ReleaseRP).unwrap();
    }
}

/// Answers one HTTP request with `response`, and returns the base URL.
fn fake_dicomweb(response: String) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        BufReader::new(&socket)
            .lines()
            .take_while(|line| !line.as_ref().unwrap().is_empty())
            .for_each(drop);
        socket.write_all(response.as_bytes()).unwrap();
    });
    format!("http://{addr}")
}

fn ok(body: &str) -> String {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
}

fn pacs(addr: String, dicomweb_url: String) -> Pacs {
    Pacs {
        addr,
        called_ae: "FAKE".to_owned(),
        calling_ae: "TEST".to_owned(),
        dicomweb_url,
    }
}

#[test]
fn refused_with_a_status() {
    let (addr, thread) = fake_pacs(reply(0xA700));
    let error = check_store(&pacs(addr, String::new()), &Image::new()).unwrap_err();
    assert!(
        matches!(error, Error::Refused { status: 0xA700, .. }),
        "{error:?}"
    );
    thread.join().unwrap(); // fails unless the association was released
}

#[test]
fn replied_success_but_not_there() {
    for answer in [
        "HTTP/1.1 204 No Content\r\n\r\n".to_owned(),
        ok("[]"),
        ok(r#"[{"00080018":{"vr":"UI","Value":["1.2.3"]}}]"#),
    ] {
        let (addr, thread) = fake_pacs(reply(0));
        let error = check_store(&pacs(addr, fake_dicomweb(answer)), &Image::new()).unwrap_err();
        assert!(matches!(error, Error::Missing { .. }), "{error:?}");
        thread.join().unwrap();
    }
}

#[test]
fn stored() {
    let image = Image::new();
    let answer = ok(&format!(
        r#"[{{"00080018":{{"vr":"UI","Value":["{}"]}}}}]"#,
        image.instance_uid
    ));
    let (addr, thread) = fake_pacs(reply(0));
    check_store(&pacs(addr, fake_dicomweb(answer)), &image).unwrap();
    thread.join().unwrap();
}

#[test]
fn query_failed() {
    let has_instance = |answer| dicomweb::has_instance(&fake_dicomweb(answer), "1.2.3");

    let error = has_instance("HTTP/1.1 500 Oops\r\n\r\n".to_owned()).unwrap_err();
    assert!(
        matches!(error, Error::QueryStatus { status: 500, .. }),
        "{error:?}"
    );

    let error = has_instance(ok("<html>")).unwrap_err();
    assert!(matches!(error, Error::QueryAnswer { .. }), "{error:?}");
}

#[test]
fn aborted() {
    let (addr, _) = fake_pacs(|mut association| {
        receive_image(&mut association);
        association.abort().unwrap();
    });
    let error = check_store(&pacs(addr, String::new()), &Image::new()).unwrap_err();
    assert!(matches!(error, Error::Aborted { .. }), "{error:?}");
}

#[test]
fn disconnected() {
    let (addr, _) = fake_pacs(|mut association| receive_image(&mut association));
    let error = check_store(&pacs(addr, String::new()), &Image::new()).unwrap_err();
    assert!(matches!(error, Error::Association { .. }), "{error:?}");
}

#[test]
fn stuck() {
    let (addr, _) = fake_pacs(|mut association| {
        receive_image(&mut association);
        // Say nothing until the other side gives up.
        let _ = association.receive();
    });
    let error = check_store(&pacs(addr, String::new()), &Image::new()).unwrap_err();
    assert!(matches!(error, Error::Timeout { .. }), "{error:?}");
}
