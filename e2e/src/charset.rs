//! Text in datasets, in the character sets that DICOM allows.
//!
//! dicom-rs converts text by itself, except when Specific Character Set has several
//! values. Japanese in ISO 2022 always does, so that one is converted here.

use std::sync::LazyLock;

use dicom_core::{DataElement, PrimitiveValue, Tag, VR, header::Header};
use dicom_dictionary_std::tags;
use dicom_encoding::{
    TransferSyntax,
    text::{EncodeTextError, SpecificCharacterSet, TextCodec},
};
use dicom_object::{InMemDicomObject, mem::InMemElement};
use dicom_transfer_syntax_registry::entries;
use snafu::{OptionExt, ResultExt};

use crate::{
    error::{CharsetSnafu, EncodeSnafu, EncodeTextSnafu, Error, ReadReplySnafu},
    pacs::Pacs,
};

/// The transfer syntax of everything but real images.
pub static IMPLICIT_VR_LITTLE_ENDIAN: LazyLock<TransferSyntax> =
    LazyLock::new(|| entries::IMPLICIT_VR_LITTLE_ENDIAN.erased());

pub const UTF_8: &str = "ISO_IR 192";
pub const HEBREW: &str = "ISO_IR 138";
/// ASCII, with escape sequences that switch to JIS X 0208 and back.
pub const JAPANESE: &str = r"\ISO 2022 IR 87";

enum Conversion {
    /// dicom-rs takes care of it.
    Done,
    /// The codec to convert with. dicom-rs reads and writes such text as Latin-1.
    Needed(SpecificCharacterSet),
}

fn conversion(dataset: &InMemDicomObject, doing: &str) -> Result<Conversion, Error> {
    let charset = text(dataset, tags::SPECIFIC_CHARACTER_SET).unwrap_or_default();
    let conversion = match charset.split('\\').collect::<Vec<_>>()[..] {
        [""] => Some(Conversion::Done),
        [single] => SpecificCharacterSet::from_code(single).map(|_| Conversion::Done),
        // The codec knows the escape sequences of both of these sets.
        ["" | "ISO 2022 IR 6", ref rest @ ..]
            if rest
                .iter()
                .all(|&term| matches!(term, "ISO 2022 IR 87" | "ISO 2022 IR 159")) =>
        {
            SpecificCharacterSet::from_code("ISO 2022 IR 87").map(Conversion::Needed)
        }
        _ => None,
    };
    conversion.context(CharsetSnafu { doing, charset })
}

/// The value of an attribute without its padding. Several values are separated by
/// backslashes, as in the encoded form.
pub fn text(dataset: &InMemDicomObject, tag: Tag) -> Option<String> {
    Some(trimmed(dataset.get(tag)?.value().primitive()?))
}

pub fn trimmed(value: &PrimitiveValue) -> String {
    let value = value.to_raw_str();
    let values: Vec<_> = value
        .split('\\')
        .map(|value| value.trim_end_matches([' ', '\0']))
        .collect();
    values.join("\\")
}

pub fn encode(
    dataset: &InMemDicomObject,
    transfer_syntax: &TransferSyntax,
    doing: &str,
) -> Result<Vec<u8>, Error> {
    let converted = match conversion(dataset, doing)? {
        Conversion::Needed(codec) => Some(
            convert(dataset, |text| encode_iso_2022(&codec, text))
                .context(EncodeTextSnafu { doing })?,
        ),
        Conversion::Done => None,
    };
    let mut bytes = Vec::new();
    converted
        .as_ref()
        .unwrap_or(dataset)
        .write_dataset_with_ts(&mut bytes, transfer_syntax)
        .context(EncodeSnafu { doing })?;
    Ok(bytes)
}

/// Decodes a dataset that the PACS sent.
pub fn decode(
    bytes: &[u8],
    syntax: &TransferSyntax,
    pacs: &Pacs,
    doing: &str,
) -> Result<InMemDicomObject, Error> {
    let called_ae = &pacs.called_ae;
    let dataset = InMemDicomObject::read_dataset_with_ts(bytes, syntax)
        .context(ReadReplySnafu { called_ae, doing })?;
    match conversion(&dataset, doing)? {
        Conversion::Done => Ok(dataset),
        Conversion::Needed(codec) => Ok(convert(&dataset, |text| {
            // Latin-1 gives every byte a character of its own, so this gets the
            // original bytes back.
            let bytes = SpecificCharacterSet::ISO_IR_100.encode(text)?;
            // Bytes that make no sense show up as a wrong value.
            let text = codec
                .decode(&bytes)
                .unwrap_or_else(|_| "\u{FFFD}".to_owned());
            Ok(PrimitiveValue::from(text))
        })
        .context(EncodeTextSnafu { doing })?),
    }
}

/// Converts the values that Specific Character Set applies to, outside of sequences.
fn convert(
    dataset: &InMemDicomObject,
    convert: impl Fn(&str) -> Result<PrimitiveValue, EncodeTextError>,
) -> Result<InMemDicomObject, EncodeTextError> {
    let elements: Result<Vec<InMemElement>, _> = dataset
        .iter()
        .map(
            |element| match (element.vr(), element.value().primitive()) {
                (
                    VR::LO | VR::LT | VR::PN | VR::SH | VR::ST | VR::UC | VR::UT,
                    Some(value @ (PrimitiveValue::Str(_) | PrimitiveValue::Strs(_))),
                ) => Ok(DataElement::new(
                    element.tag(),
                    element.vr(),
                    convert(&value.to_raw_str())?,
                )),
                _ => Ok(element.clone()),
            },
        )
        .collect();
    Ok(InMemDicomObject::from_element_iter(elements?))
}

fn encode_iso_2022(
    codec: &SpecificCharacterSet,
    text: &str,
) -> Result<PrimitiveValue, EncodeTextError> {
    let mut bytes = codec.encode(text)?;
    // A value has to end in ASCII (DICOM PS3.5, 6.1.2.5.3), which the codec leaves out.
    if text.ends_with(|last: char| !last.is_ascii()) {
        bytes.extend(b"\x1b(B");
    }
    if bytes.len() % 2 == 1 {
        bytes.push(b' ');
    }
    Ok(PrimitiveValue::from(bytes))
}
