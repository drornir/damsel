//! PDUs that are right by themselves, but come at the wrong time.

use super::{
    bytes::{ABORT, ACCEPT, COMMAND, DATA, HEADER, REJECT, RELEASE, RELEASED, pdu, pdv},
    cases::{
        Case,
        Ending::{self, Aborted, Closed, Rejected, Released, Works},
        OUR_MAXIMUM, Then,
    },
};

/// Where the protocol version is in an A-ASSOCIATE-RQ. It has a bit for each version.
const VERSIONS: usize = 7;

/// `request` is an A-ASSOCIATE-RQ, and `echo` a C-ECHO in a P-DATA-TF.
pub fn cases(request: &[u8], echo: &[u8]) -> Vec<Case> {
    let case = |name, requirements, opening: &[u8], then, expected| Case {
        name,
        requirements,
        opening: opening.to_vec(),
        then,
        is_slow: false,
        maximum: OUR_MAXIMUM,
        expected,
    };
    let versions = |name, versions, expected| {
        let mut opening = request.to_vec();
        opening[VERSIONS] = versions;
        let then = Then::Send(echo.to_vec());
        case(name, &["DIMSE-CON-005"], &opening, then, expected)
    };
    // Sta2. The table has AA-1 for them, which has no reason.
    let instead = |name, opening: &[u8], expected| {
        let then = Then::Send(Vec::new());
        let requirements = &["DIMSE-CON-001", "DIMSE-CON-019"];
        case(name, requirements, opening, then, expected)
    };
    // Sta6.
    let sends = |name, requirements, bytes: Vec<u8>, expected| {
        case(name, requirements, request, Then::Send(bytes), expected)
    };
    // Sta13.
    let afterwards = |name, requirements, bytes: Vec<u8>, expected: Ending| {
        let then = Then::Afterwards(echo.to_vec(), bytes);
        case(name, requirements, request, then, expected)
    };

    // They have the same fields.
    let accept = pdu(ACCEPT, &request[HEADER..]);
    let reject = pdu(REJECT, &[0, 1, 1, 1]);
    let [release, released, abort] = [RELEASE, RELEASED, ABORT].map(|kind| pdu(kind, &[0; 4]));
    let unknown = pdu(8, &[0; 4]);
    let unexpected = Aborted(2, 2);
    let in_order = &["DIMSE-CON-001", "DIMSE-CON-018"];
    vec![
        versions(
            "a request for another protocol version",
            0b10,
            Rejected(1, 2, 2),
        ),
        versions("a request for two protocol versions", 0b11, Works),
        instead("a P-DATA-TF instead of a request", echo, Aborted(0, 0)),
        instead("an acceptance instead of a request", &accept, Aborted(0, 0)),
        instead("a rejection instead of a request", &reject, Aborted(0, 0)),
        instead("a release instead of a request", &release, Aborted(0, 0)),
        instead(
            "an answer to a release instead of a request",
            &released,
            Aborted(0, 0),
        ),
        instead("an abort instead of a request", &abort, Closed),
        sends(
            "a second request",
            &["DIMSE-CON-001", "DIMSE-CON-004"],
            request.to_vec(),
            unexpected,
        ),
        sends("an acceptance from us", in_order, accept, unexpected),
        sends("a rejection from us", in_order, reject, unexpected),
        sends(
            "an answer to a release that nobody asked for",
            in_order,
            released.clone(),
            unexpected,
        ),
        sends("an abort", &["DIMSE-CON-001"], abort.clone(), Closed),
        sends(
            "a release without a message before it",
            &["DIMSE-CON-015"],
            release.clone(),
            Released,
        ),
        sends(
            "a release in the middle of a message",
            &["DIMSE-CON-017", "DIMSE-CON-018"],
            [pdu(DATA, &pdv(1, COMMAND, &[0; 4])), release].concat(),
            Aborted(0, 0),
        ),
        sends(
            "an unknown PDU, and a lot of data after it",
            &["DIMSE-CON-021"],
            [
                &unknown[..],
                &pdu(DATA, &pdv(1, COMMAND, &[0; 4096])).repeat(64),
            ]
            .concat(),
            Aborted(2, 1),
        ),
        afterwards(
            "nothing after a release",
            &["DIMSE-CON-012"],
            Vec::new(),
            Works,
        ),
        afterwards(
            "data after a release",
            &["DIMSE-CON-001", "DIMSE-CON-021"],
            [echo, &released].concat(),
            Works,
        ),
        afterwards(
            "a second request after a release",
            &["DIMSE-CON-004", "DIMSE-CON-020"],
            request.to_vec(),
            unexpected,
        ),
        afterwards(
            "an unknown PDU after a release",
            &["DIMSE-CON-020"],
            unknown,
            Aborted(2, 1),
        ),
        afterwards(
            "an abort after a release",
            &["DIMSE-CON-001"],
            abort,
            Closed,
        ),
    ]
}
