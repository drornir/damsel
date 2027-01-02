//! Writes and reads the protocol byte by byte, without dicom-rs, which can't send anything
//! wrong and hides what is odd in what it gets.

pub const REQUEST: u8 = 0x01;
pub const ACCEPT: u8 = 0x02;
pub const REJECT: u8 = 0x03;
pub const DATA: u8 = 0x04;
pub const RELEASE: u8 = 0x05;
pub const RELEASED: u8 = 0x06;
pub const ABORT: u8 = 0x07;

pub const APPLICATION_CONTEXT: u8 = 0x10;
pub const OFFERED: u8 = 0x20;
pub const ANSWERED: u8 = 0x21;
pub const ABSTRACT_SYNTAX: u8 = 0x30;
pub const TRANSFER_SYNTAX: u8 = 0x40;
pub const USER_INFORMATION: u8 = 0x50;
pub const MAXIMUM_LENGTH: u8 = 0x51;
pub const CLASS_UID: u8 = 0x52;
pub const ASYNCHRONOUS: u8 = 0x53;
pub const ROLES: u8 = 0x54;
pub const VERSION_NAME: u8 = 0x55;
pub const EXTENDED: u8 = 0x56;
pub const COMMON_EXTENDED: u8 = 0x57;
pub const IDENTITY: u8 = 0x58;
pub const IDENTITY_ANSWER: u8 = 0x59;

/// Of a PDU, before its contents.
pub const HEADER: usize = 6;

/// Where the items of an A-ASSOCIATE-RQ and -AC start, with the header.
pub const ITEMS: usize = 74;

/// Bits of the control header of a PDV.
pub const COMMAND: u8 = 1;
pub const LAST: u8 = 2;

pub fn pdu(kind: u8, contents: &[u8]) -> Vec<u8> {
    let length = u32::try_from(contents.len()).expect("a PDU should be short");
    pdu_with(kind, 0, length, contents)
}

/// With any length field.
pub fn pdu_with(kind: u8, reserved: u8, length: u32, contents: &[u8]) -> Vec<u8> {
    [&[kind, reserved][..], &length.to_be_bytes(), contents].concat()
}

pub fn item(kind: u8, contents: &[u8]) -> Vec<u8> {
    let length = u16::try_from(contents.len()).expect("an item should be short");
    item_with(kind, 0, length, contents)
}

/// With any length field.
pub fn item_with(kind: u8, reserved: u8, length: u16, contents: &[u8]) -> Vec<u8> {
    [&[kind, reserved][..], &length.to_be_bytes(), contents].concat()
}

/// A UID without the NULs at the end.
pub fn trimmed(mut uid: &[u8]) -> &[u8] {
    while let Some(rest) = uid.strip_suffix(&[0]) {
        uid = rest;
    }
    uid
}

pub fn pdv(context: u8, control: u8, data: &[u8]) -> Vec<u8> {
    let length = u32::try_from(data.len() + 2).expect("a PDV should be short");
    [&length.to_be_bytes()[..], &[context, control], data].concat()
}

/// An element of a dataset in Implicit VR Little Endian, as in all commands.
pub fn element(group: u16, element: u16, value: &[u8]) -> Vec<u8> {
    let length = u32::try_from(value.len()).expect("a value should be short");
    [
        &group.to_le_bytes()[..],
        &element.to_le_bytes(),
        &length.to_le_bytes(),
        value,
    ]
    .concat()
}

/// Padded as in commands and datasets, where values have an even length.
pub fn uid(uid: &str) -> Vec<u8> {
    let mut bytes = uid.as_bytes().to_vec();
    if !bytes.len().is_multiple_of(2) {
        bytes.push(0);
    }
    bytes
}

/// A command from its elements, by their number in group 0000.
pub fn command(elements: &[(u16, &[u8])]) -> Vec<u8> {
    let elements = elements
        .iter()
        .map(|(number, value)| element(0, *number, value));
    let elements = Vec::from_iter(elements).concat();
    let length = u32::try_from(elements.len()).expect("a command should be short");
    [element(0, 0, &length.to_le_bytes()), elements].concat()
}

/// An element with its group and number.
pub type Tagged<'a> = ((u16, u16), &'a [u8]);

/// The elements of a command or of a dataset in Implicit VR Little Endian. `None` if they don't end where `bytes` does.
pub fn elements(mut bytes: &[u8]) -> Option<Vec<Tagged<'_>>> {
    let mut elements = Vec::new();
    while !bytes.is_empty() {
        let (header, rest) = bytes.split_first_chunk::<8>()?;
        let length = u32::from_le_bytes(header[4..].try_into().ok()?);
        let (value, rest) = rest.split_at_checked(length.try_into().ok()?)?;
        let [group, number] = [0, 2].map(|at| u16::from_le_bytes([header[at], header[at + 1]]));
        elements.push(((group, number), value));
        bytes = rest;
    }
    Some(elements)
}

/// The value of an element of a command.
pub fn value(mut command: &[u8], number: u16) -> Option<&[u8]> {
    loop {
        let (header, rest) = command.split_first_chunk::<8>()?;
        let length = u32::from_le_bytes(header[4..].try_into().ok()?);
        let (value, rest) = rest.split_at_checked(length.try_into().ok()?)?;
        if header[..4] == [0, 0, number.to_le_bytes()[0], number.to_le_bytes()[1]] {
            return Some(value);
        }
        command = rest;
    }
}

pub fn number(command: &[u8], element: u16) -> Option<u16> {
    Some(u16::from_le_bytes(
        value(command, element)?.try_into().ok()?,
    ))
}

pub struct Item<'a> {
    pub kind: u8,
    pub reserved: u8,
    pub contents: &'a [u8],
}

/// The items one after the other, or `None` if they don't end where `bytes` does.
pub fn items(mut bytes: &[u8]) -> Option<Vec<Item<'_>>> {
    let mut items = Vec::new();
    while !bytes.is_empty() {
        let (&[kind, reserved, high, low], rest) = bytes.split_first_chunk()?;
        let (contents, rest) = rest.split_at_checked(u16::from_be_bytes([high, low]).into())?;
        items.push(Item {
            kind,
            reserved,
            contents,
        });
        bytes = rest;
    }
    Some(items)
}

pub struct Pdv<'a> {
    pub context: u8,
    pub control: u8,
    pub data: &'a [u8],
}

/// The PDVs in the contents of a P-DATA-TF, or `None` if they don't end where it does.
pub fn pdvs(mut bytes: &[u8]) -> Option<Vec<Pdv<'_>>> {
    let mut pdvs = Vec::new();
    while !bytes.is_empty() {
        let (&length, rest) = bytes.split_first_chunk()?;
        let length = u32::from_be_bytes(length).try_into().ok()?;
        let (pdv, rest) = rest.split_at_checked(length)?;
        let &[context, control, ref data @ ..] = pdv else {
            return None;
        };
        pdvs.push(Pdv {
            context,
            control,
            data,
        });
        bytes = rest;
    }
    Some(pdvs)
}
