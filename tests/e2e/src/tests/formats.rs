//! Tiny images in several formats. DCMTK's `dcmcjpeg` and `dcmcrle`, and OpenJPEG's
//! `opj_compress -n 2`, compressed the pixels that the functions here make.

use dicom_core::value::PixelFragmentSequence;

use super::*;
use pixels::{Comparison, Formatted, Undecodable};

const ROWS: u16 = 5;
const COLUMNS: u16 = 7;

macro_rules! frames {
    ($($name:literal),+) => {
        vec![$(include_bytes!(concat!("formats/", $name)).to_vec()),+]
    };
}

/// 12 bits in 16, and two frames.
fn gray() -> Vec<u8> {
    let value =
        |frame: u16, at: u16| (frame * 1000 + at / COLUMNS * 300 + at % COLUMNS * 37 + 5) % 4096;
    let frames = (0..2).flat_map(|frame| (0..ROWS * COLUMNS).map(move |at| value(frame, at)));
    frames.flat_map(u16::to_le_bytes).collect()
}

fn signed() -> Vec<u8> {
    let value = |at: u16| i32::from(at / COLUMNS) * 9000 + i32::from(at % COLUMNS) * 701 - 20000;
    (0..ROWS * COLUMNS)
        .flat_map(|at| i16::try_from(value(at)).unwrap().to_le_bytes())
        .collect()
}

/// Of a pixel of the image in RGB.
fn sample(at: u16, color: u16) -> u8 {
    u8::try_from((at / COLUMNS * 40 + at % COLUMNS * 7 + color * 90 + 1) % 256).unwrap()
}

fn color() -> Vec<u8> {
    let pixels = (0..ROWS * COLUMNS).flat_map(|at| (0..3).map(move |color| sample(at, color)));
    // The length of a value is even.
    pixels.chain([0]).collect()
}

fn planar_color() -> Vec<u8> {
    let pixels = (0..3).flat_map(|color| (0..ROWS * COLUMNS).map(move |at| sample(at, color)));
    pixels.chain([0]).collect()
}

#[derive(Clone)]
pub struct Case {
    pub format: &'static TransferSyntax,
    pub dataset: InMemDicomObject,
}

impl Case {
    fn new(format: &str, frames: u16, numbers: &[(Tag, u16)], pixels: InMemElement) -> Self {
        let mut dataset = InMemDicomObject::from_element_iter([
            number(tags::ROWS, ROWS),
            number(tags::COLUMNS, COLUMNS),
            element(tags::NUMBER_OF_FRAMES, &frames.to_string()),
            pixels,
        ]);
        for &(tag, value) in numbers {
            dataset.put(number(tag, value));
        }
        Self {
            format: transfer_syntax(format),
            dataset,
        }
    }

    fn compare(&self, got: &Self) -> Result<Comparison, Undecodable> {
        let [sent, got] = [self, got].map(|it| Formatted {
            dataset: &it.dataset,
            format: it.format,
        });
        pixels::compare(sent, got)
    }

    /// Changes the bytes of the pixels, or those of the last frame if they are compressed.
    pub fn tamper(&mut self, tamper: impl FnOnce(&mut Vec<u8>)) {
        let pixels = self.dataset.take(tags::PIXEL_DATA).unwrap();
        self.dataset.put(match pixels.value().fragments() {
            Some(fragments) => {
                let mut fragments = fragments.to_vec();
                tamper(fragments.last_mut().unwrap());
                compressed(fragments)
            }
            None => {
                let mut bytes = pixels.value().primitive().unwrap().to_bytes().into_owned();
                tamper(&mut bytes);
                uncompressed(bytes)
            }
        });
    }
}

type InMemElement = known_set::Element;

fn compressed(frames: Vec<Vec<u8>>) -> InMemElement {
    let pixels = PixelFragmentSequence::new(vec![], frames);
    DataElement::new(tags::PIXEL_DATA, VR::OB, pixels)
}

fn uncompressed(bytes: Vec<u8>) -> InMemElement {
    DataElement::new(tags::PIXEL_DATA, VR::OW, PrimitiveValue::from(bytes))
}

/// The same image in several formats. The first one is uncompressed.
pub fn gray_cases() -> Vec<Case> {
    let numbers = [
        (tags::SAMPLES_PER_PIXEL, 1),
        (tags::BITS_ALLOCATED, 16),
        (tags::BITS_STORED, 12),
        (tags::HIGH_BIT, 11),
        (tags::PIXEL_REPRESENTATION, 0),
    ];
    let case = |format, pixels| Case::new(format, 2, &numbers, pixels);
    vec![
        case(uids::EXPLICIT_VR_LITTLE_ENDIAN, uncompressed(gray())),
        case(
            uids::JPEG_LOSSLESS_SV1,
            compressed(frames!["gray-1.jpg", "gray-2.jpg"]),
        ),
        case(
            uids::RLE_LOSSLESS,
            compressed(frames!["gray-1.rle", "gray-2.rle"]),
        ),
    ]
}

fn signed_cases() -> Vec<Case> {
    let numbers = [
        (tags::SAMPLES_PER_PIXEL, 1),
        (tags::BITS_ALLOCATED, 16),
        (tags::BITS_STORED, 16),
        (tags::HIGH_BIT, 15),
        (tags::PIXEL_REPRESENTATION, 1),
    ];
    let case = |format, pixels| Case::new(format, 1, &numbers, pixels);
    vec![
        case(uids::EXPLICIT_VR_LITTLE_ENDIAN, uncompressed(signed())),
        case(uids::JPEG_LOSSLESS_SV1, compressed(frames!["signed.jpg"])),
        case(uids::RLE_LOSSLESS, compressed(frames!["signed.rle"])),
        case(uids::JPEG2000_LOSSLESS, compressed(frames!["signed.j2k"])),
    ]
}

pub fn color_cases() -> Vec<Case> {
    let case = |format, planar, pixels| {
        let numbers = [
            (tags::SAMPLES_PER_PIXEL, 3),
            (tags::BITS_ALLOCATED, 8),
            (tags::BITS_STORED, 8),
            (tags::HIGH_BIT, 7),
            (tags::PIXEL_REPRESENTATION, 0),
            (tags::PLANAR_CONFIGURATION, planar),
        ];
        Case::new(format, 1, &numbers, pixels)
    };
    vec![
        case(uids::EXPLICIT_VR_LITTLE_ENDIAN, 0, uncompressed(color())),
        case(
            uids::EXPLICIT_VR_LITTLE_ENDIAN,
            1,
            uncompressed(planar_color()),
        ),
        case(uids::JPEG_LOSSLESS_SV1, 0, compressed(frames!["color.jpg"])),
        case(uids::RLE_LOSSLESS, 1, compressed(frames!["color.rle"])),
        case(uids::JPEG2000_LOSSLESS, 0, compressed(frames!["color.j2k"])),
    ]
}

#[test]
fn same_pixels_in_every_format() {
    for cases in [gray_cases(), signed_cases(), color_cases()] {
        for (sent, got) in cases
            .iter()
            .flat_map(|sent| cases.iter().map(move |got| (sent, got)))
        {
            let formats = [sent, got].map(|it| it.format.name());
            match sent.compare(got) {
                Ok(Comparison::Same) => {}
                Ok(Comparison::Different(wrong)) => panic!("{formats:?}: {wrong}"),
                Ok(Comparison::NotComparable) => panic!("{formats:?} were not compared"),
                Err(error) => panic!("{formats:?}: {}", snafu::Report::from_error(error)),
            }
        }
    }
}

#[test]
fn another_pixel_in_every_format() {
    for cases in [gray_cases(), signed_cases(), color_cases()] {
        let mut wrong = cases[0].clone();
        wrong.tamper(|pixels| pixels[24] ^= 1);
        for right in &cases {
            for (sent, got) in [(right, &wrong), (&wrong, right)] {
                let Ok(Comparison::Different(wrong)) = sent.compare(got) else {
                    panic!("{}", right.format.name());
                };
                assert_eq!(wrong.to_string(), "is wrong from byte 25 on");
            }
        }
    }
}

/// Compression doesn't keep the bits that mean nothing.
#[test]
fn unused_bits() {
    let cases = gray_cases();
    for (mask, is_same) in [(0xF0, true), (0x08, false)] {
        let mut uncompressed = cases[0].clone();
        uncompressed.tamper(|pixels| pixels[25] ^= mask);
        let result = uncompressed.compare(&cases[1]).unwrap();
        assert_eq!(matches!(result, Comparison::Same), is_same, "{mask:#x}");
    }
}

/// Each of these must say what is wrong, and not stop the harness.
#[test]
fn undecodable_pixels() {
    let gray = gray_cases();
    let broken = |index: usize, tamper: &dyn Fn(&mut Case)| {
        let mut got = gray[index].clone();
        tamper(&mut got);
        match gray[0].compare(&got) {
            Err(error) => snafu::Report::from_error(error).to_string(),
            Ok(_) => panic!("{index} can be decoded"),
        }
    };
    let cut = |length| move |case: &mut Case| case.tamper(|bytes| bytes.truncate(length));
    let set = |tag, value| {
        move |case: &mut Case| {
            case.dataset.put(number(tag, value));
        }
    };
    let one_frame = |case: &mut Case| {
        case.dataset.put(compressed(frames!["gray-1.rle"]));
    };
    for (error, expected) in [
        (
            broken(0, &cut(66)),
            "there are 66 bytes of pixels instead of 140",
        ),
        (broken(1, &cut(66)), "frame 1 is no valid JPEG"),
        (
            broken(2, &cut(66)),
            "frame 1 can't be decoded\n\nCaused by this error:\n  1: Invalid RLE",
        ),
        (broken(2, &cut(100)), "the decoder can't handle them"),
        (
            broken(1, &set(tags::ROWS, 4)),
            "there are 70 bytes of pixels instead of 56",
        ),
        (
            broken(1, &set(tags::ROWS, 0)),
            "Rows is missing or makes no sense",
        ),
        (
            broken(1, &set(tags::HIGH_BIT, 16)),
            "HighBit is missing or makes no sense",
        ),
        (broken(2, &one_frame), "frame 1 is missing"),
    ] {
        assert!(error.starts_with(expected), "{error}");
    }
}
