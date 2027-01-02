//! Compares the pixels of an image that came back in another format than we sent it in.

use std::panic::{self, AssertUnwindSafe};

use dicom_core::Tag;
use dicom_dictionary_std::{tags, uids};
use dicom_encoding::{
    TransferSyntax,
    adapters::{DecodeError, PixelDataObject},
};
use dicom_object::{FileMetaTableBuilder, InMemDicomObject, WithMetaError};
use hayro_jpeg2000::{DecodeSettings, DecoderContext, Image};
use snafu::{OptionExt, ResultExt, Snafu, ensure};

use crate::{
    compare::{Problem, Wrong},
    find::attribute_name,
};

/// Why pixels can't be decoded.
#[derive(Debug, Snafu)]
pub enum Undecodable {
    #[snafu(display("{} is missing or makes no sense", attribute_name(*tag)))]
    Attribute { tag: Tag },

    #[snafu(display("could not prepare it for the decoder"))]
    Meta { source: WithMetaError },

    #[snafu(display("frame {frame} is missing"))]
    NoFrame { frame: u32 },

    #[snafu(display("frame {frame} is no valid JPEG"))]
    Jpeg {
        frame: u32,
        source: jpeg_decoder::Error,
    },

    #[snafu(display("frame {frame} is no valid JPEG 2000"))]
    Jpeg2000 {
        frame: u32,
        source: hayro_jpeg2000::error::DecodeError,
    },

    #[snafu(display("frame {frame} can't be decoded"))]
    Frame { frame: u32, source: DecodeError },

    #[snafu(display("the decoder can't handle them"))]
    Panicked,

    #[snafu(display("there are {length} bytes of pixels instead of {expected}"))]
    Length { length: usize, expected: usize },
}

pub enum Comparison {
    Same,
    Different(Wrong),
    /// Lossy formats decode a bit differently everywhere, and for some formats we have no
    /// decoder.
    NotComparable,
}

/// An image, and the format that it is in.
#[derive(Clone, Copy)]
pub struct Formatted<'a> {
    pub dataset: &'a InMemDicomObject,
    pub format: &'a TransferSyntax,
}

/// Fails if the pixels that we got can't be decoded.
pub fn compare(sent: Formatted, got: Formatted) -> Result<Comparison, Undecodable> {
    // First, because it is of no use to anyone if it can't be decoded, whatever we sent.
    let got_pixels = got.pixels()?;
    let is_same_format = sent.format.uid() == got.format.uid();
    let sent_pixels = match is_lossless(sent.format) || is_same_format {
        // If our own can't be decoded, that is no fault of the PACS.
        true => sent.pixels().ok().flatten(),
        false => None,
    };
    Ok(match (sent_pixels, got_pixels) {
        (Some(sent), Some(got)) => match Wrong::bytes(&sent, &got) {
            Some(wrong) => Comparison::Different(wrong),
            None => Comparison::Same,
        },
        // It had no reason to change them.
        _ if is_same_format => Comparison::Different(Wrong::Different),
        _ => Comparison::NotComparable,
    })
}

/// Whether an attribute had to change because the pixels are in another format.
pub fn follows_format(problem: &Problem, got: &TransferSyntax) -> bool {
    let Problem::Value {
        tag,
        got: Some(value),
        expected,
        ..
    } = problem
    else {
        return false;
    };
    match *tag {
        // The comparison of the pixels heeds it.
        tags::PLANAR_CONFIGURATION => true,
        // JPEG 2000 has its own way to store RGB (DICOM PS3.5, 8.2.4).
        tags::PHOTOMETRIC_INTERPRETATION => match (expected.as_str(), value.as_str()) {
            ("YBR_RCT", "RGB") => true,
            ("RGB", "YBR_RCT") => got.is_encapsulated_pixel_data(),
            _ => false,
        },
        _ => false,
    }
}

/// Whether the format can't lose anything.
fn is_lossless(format: &TransferSyntax) -> bool {
    !format.is_encapsulated_pixel_data()
        || matches!(
            format.uid(),
            uids::ENCAPSULATED_UNCOMPRESSED_EXPLICIT_VR_LITTLE_ENDIAN
                | uids::RLE_LOSSLESS
                | uids::JPEG_LOSSLESS
                | uids::JPEG_LOSSLESS_SV1
                | uids::JPEGLS_LOSSLESS
                | uids::JPEG2000_LOSSLESS
                | uids::HTJ2K_LOSSLESS
                | uids::HTJ2K_LOSSLESS_RPCL
                | uids::JPEGXL_LOSSLESS
        )
}

/// Whether images can be in this format without having lost anything.
pub fn may_be_lossless(format: &TransferSyntax) -> bool {
    is_lossless(format) || matches!(format.uid(), uids::JPEG2000 | uids::HTJ2K | uids::JPEGXL)
}

impl Formatted<'_> {
    /// The pixels as [`Layout`] describes them, or `None` if we have no decoder.
    fn pixels(self) -> Result<Option<Vec<u8>>, Undecodable> {
        let decode = || {
            let layout = Layout::of(self.dataset)?;
            let pixels = match self.format.is_encapsulated_pixel_data() {
                true => self.decompressed(&layout)?,
                false => Some(self.uncompressed(&layout)?),
            };
            Ok(pixels.map(|pixels| layout.without_unused_bits(pixels)))
        };
        // The RLE decoder panics when a frame is too short, and we do when a size is absurd.
        panic::catch_unwind(AssertUnwindSafe(decode)).unwrap_or_else(|_| PanickedSnafu.fail())
    }

    fn uncompressed(self, layout: &Layout) -> Result<Vec<u8>, Undecodable> {
        let element = self.dataset.get(tags::PIXEL_DATA);
        let value = element.and_then(|element| element.value().primitive());
        let mut pixels = value
            .context(NoFrameSnafu { frame: 0_u32 })?
            .to_bytes()
            .into_owned();
        let (length, expected) = (pixels.len(), layout.frame_length * layout.frames as usize);
        // There may be a byte of padding.
        ensure!(
            length == expected.next_multiple_of(2),
            LengthSnafu { length, expected }
        );
        pixels.truncate(expected);
        if number(self.dataset, tags::PLANAR_CONFIGURATION).unwrap_or(0) == 0 {
            return Ok(pixels);
        }
        // All the red of a frame comes first, then all the green, then all the blue.
        let plane = layout.frame_length / layout.samples;
        let frames = pixels.chunks(layout.frame_length);
        let interleaved = frames.flat_map(|frame| {
            (0..plane)
                .step_by(layout.sample_length)
                .flat_map(move |at| (0..layout.samples).map(move |sample| sample * plane + at))
                .flat_map(|at| &frame[at..at + layout.sample_length])
        });
        Ok(interleaved.copied().collect())
    }

    fn decompressed(self, layout: &Layout) -> Result<Option<Vec<u8>>, Undecodable> {
        let format = self.format.uid();
        let is_known = matches!(
            format,
            uids::JPEG_LOSSLESS
                | uids::JPEG_LOSSLESS_SV1
                | uids::JPEG2000_LOSSLESS
                | uids::JPEG2000
        );
        let other = self.format.pixel_data_reader();
        if !is_known && other.is_none() {
            return Ok(None);
        }
        let meta = FileMetaTableBuilder::new()
            .media_storage_sop_class_uid("")
            .media_storage_sop_instance_uid("")
            .transfer_syntax(format);
        let image = self.dataset.clone().with_meta(meta).context(MetaSnafu)?;
        let mut pixels = Vec::new();
        for frame in 0..layout.frames {
            let compressed = image
                .frame_pixel_data(frame)
                .context(NoFrameSnafu { frame })?;
            let start = pixels.len();
            match (format, other) {
                (uids::JPEG_LOSSLESS | uids::JPEG_LOSSLESS_SV1, _) => pixels.extend(
                    jpeg_decoder::Decoder::new(&*compressed)
                        .decode()
                        .context(JpegSnafu { frame })?,
                ),
                (_, Some(other)) => other
                    .decode_frame(&image, frame, &mut pixels)
                    .context(FrameSnafu { frame })?,
                _ => pixels.extend(jpeg2000(&compressed, layout).context(Jpeg2000Snafu { frame })?),
            }
            let (length, expected) = (pixels.len() - start, layout.frame_length);
            ensure!(length == expected, LengthSnafu { length, expected });
        }
        Ok(Some(pixels))
    }
}

/// Exact for up to 16 bits, as the decoder works with `f32`.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the decoder gives whole numbers that are far smaller than an `i64`"
)]
fn jpeg2000(frame: &[u8], layout: &Layout) -> Result<Vec<u8>, hayro_jpeg2000::error::DecodeError> {
    let settings = DecodeSettings {
        strict: true,
        ..DecodeSettings::default()
    };
    let image = Image::new(frame, &settings)?;
    let mut context = DecoderContext::default();
    let decoded = image.decode(&mut context)?;
    let colors = decoded.components();
    // The decoder adds half of the range to signed samples, so that none is negative. Where
    // the sign is comes from ISO/IEC 15444-1, A.5.1.
    let is_signed = frame.get(42).is_some_and(|size| size & 0x80 != 0);
    let added = match is_signed {
        true => 1 << (image.original_bit_depth() - 1),
        false => 0,
    };
    let length = colors.iter().map(|color| color.samples().len()).min();
    let samples =
        (0..length.unwrap_or(0)).flat_map(|at| colors.iter().map(move |it| it.samples()[at]));
    Ok(samples
        .flat_map(|sample| {
            let sample = sample.round() as i64 - added;
            sample.to_le_bytes().into_iter().take(layout.sample_length)
        })
        .collect())
}

/// How the pixels of an image are laid out once they are decoded: the samples of a pixel
/// are next to each other, with the least significant byte first.
struct Layout {
    frames: u32,
    /// In bytes, like the other lengths.
    frame_length: usize,
    sample_length: usize,
    /// For each pixel, such as 3 in RGB.
    samples: usize,
    /// The bits of a sample that mean something.
    used_bits: u64,
}

impl Layout {
    fn of(image: &InMemDicomObject) -> Result<Self, Undecodable> {
        let required = |tag| {
            let number = number(image, tag).filter(|&number| number > 0);
            number.context(AttributeSnafu { tag })
        };
        let samples = required(tags::SAMPLES_PER_PIXEL)?;
        let allocated = required(tags::BITS_ALLOCATED)?;
        let stored = required(tags::BITS_STORED)?;
        let highest = number(image, tags::HIGH_BIT).unwrap_or(stored - 1);
        ensure!(
            [8, 16, 32, 64].contains(&allocated),
            AttributeSnafu {
                tag: tags::BITS_ALLOCATED
            }
        );
        ensure!(
            (stored - 1..allocated).contains(&highest),
            AttributeSnafu {
                tag: tags::HIGH_BIT
            }
        );
        let sample_length = allocated / 8;
        let pixels = required(tags::ROWS)? * required(tags::COLUMNS)?;
        let frames = number(image, tags::NUMBER_OF_FRAMES).unwrap_or(1);
        Ok(Self {
            frames: u32::try_from(frames).ok().context(AttributeSnafu {
                tag: tags::NUMBER_OF_FRAMES,
            })?,
            frame_length: pixels * samples * sample_length,
            sample_length,
            samples,
            used_bits: u64::MAX >> (64 - stored) << (highest + 1 - stored),
        })
    }

    /// Compression may drop the bits that no pixel uses, or fill them with the sign.
    fn without_unused_bits(&self, mut pixels: Vec<u8>) -> Vec<u8> {
        let used = &self.used_bits.to_le_bytes()[..self.sample_length];
        for (byte, used) in pixels.iter_mut().zip(used.iter().cycle()) {
            *byte &= used;
        }
        pixels
    }
}

fn number(image: &InMemDicomObject, tag: Tag) -> Option<usize> {
    image.get(tag)?.to_int().ok()
}
