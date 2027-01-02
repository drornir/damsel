//! What came out of a run, as data. Every view of a run is made from this file and from
//! nothing else, so it also has what isn't known and what wasn't checked.

use std::{
    error::Error as StdError,
    fmt,
    fs::{self, File},
    io::{self, Write},
    path::Path,
};

use dicom_core::Tag;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use snafu::{CleanedErrorText, ResultExt, ensure};
use sysinfo::{CpuRefreshKind, MemoryRefreshKind, RefreshKind, System};
use uuid::Uuid;

use crate::{
    compare::{self, Action, Difference},
    error::{Error, ReadResultsSnafu, SaveResultsSnafu, UnknownFormatSnafu},
    find::{self, Level, attribute_name, is_private},
    pacs::{self, AcceptedKind, PacsName},
    private::{Private, Text},
    setup::Setup,
};

/// Goes up with every change that makes someone who knows only the other version
/// misunderstand the file.
const FORMAT: u32 = 1;

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Results {
    format: u32,
    pub started: Timestamp,
    pub harness: Harness,
    /// Speeds only compare on the same one.
    pub machine: Machine,
    pub pacs: Vec<Pacs>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Harness {
    pub version: String,
    /// A debug build is slow, and that shows in the speed of the PACS.
    pub is_release_build: bool,
}

/// `None` is what the system doesn't tell.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Machine {
    /// The model.
    pub cpu: Option<String>,
    pub cores: Option<usize>,
    pub memory_bytes: Option<u64>,
    pub os: Option<String>,
}

/// A PACS, and what came out of the checks on it.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Pacs {
    pub name: PacsName,
    pub addr: Text,
    pub called_ae: Text,
    pub calling_ae: Text,
    /// What the PACS says about itself when it accepts an association, so this is about
    /// what really ran. It can be the name and version of a library that the PACS is made
    /// with. `None` if it accepted none.
    pub implementation: Option<Implementation>,
    /// From `tests/e2e/other-pacs`, if the PACS is where that puts it. Unless it is certain,
    /// we don't see whether that is what runs there. `None` means that version and settings
    /// are unknown.
    pub setup: Option<Setup>,
    pub checks: Vec<Check>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Implementation {
    pub class_uid: Option<Text>,
    /// Optional in DICOM.
    pub version_name: Option<Text>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Check {
    pub settings: Settings,
    pub started: Timestamp,
    pub seconds: f64,
    pub outcome: Outcome,
    pub numbers: Numbers,
    /// All of them, in the order in which they came up.
    pub problems: Vec<Problem>,
    /// The accepted differences that came up.
    pub accepted: Vec<Accepted>,
}

/// Which check it is, and what it was asked to do.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "check", rename_all = "snake_case")]
pub enum Settings {
    Store {
        real_images: bool,
    },
    Find {
        real_images: bool,
    },
    Move {
        real_images: bool,
        listen: Text,
    },
    Protocol {
        listen: Text,
    },
    Crash {
        rounds: u16,
        /// Whether `--kill` and `--start` were given. What they were isn't saved, because
        /// commands can have passwords in them.
        own_commands: bool,
        listen: Text,
    },
    Load {
        scanners: Vec<u16>,
        images_per_scanner: u16,
        /// Width and height in pixels. Files from before this was an option don't have it.
        #[serde(default = "ct_size")]
        image_size: u16,
        listen: Text,
    },
}

fn ct_size() -> u16 {
    512
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum Outcome {
    Passed,
    /// The check got to the end, and found problems.
    Failed,
    /// It stopped halfway. What it found until then is there.
    CouldNotFinish {
        /// What failed, followed by its causes.
        error: Vec<Text>,
    },
    /// It stopped before the PACS replied to a single image, so it says nothing about the
    /// PACS.
    CouldNotRun {
        error: Vec<Text>,
    },
}

/// A number that a check doesn't look at is `None`.
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Numbers {
    /// That we sent, or had ready to send.
    pub images: usize,
    /// Possibly with a warning.
    pub confirmed: usize,
    pub with_warning: Vec<Warned>,
    /// What the PACS may turn down, so these images weren't sent.
    pub not_accepted: Vec<NotAccepted>,
    /// Images that came back in another format, so that their pixels couldn't be compared.
    /// The old name is from when that was so for every other format.
    #[serde(alias = "decompressed")]
    pub not_compared: Option<usize>,
    /// Confirmed images that the PACS doesn't send back.
    pub lost: Option<usize>,
    /// Images that came back different.
    pub changed: Option<usize>,
    /// C-FIND and C-MOVE requests, and those of them that the PACS answered to the end.
    pub queries: usize,
    pub queries_answered: usize,
    /// The crashes, if that is what the check is about.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rounds: Vec<Round>,
    /// One for each number of scanners, if that is what the check is about.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub loads: Vec<Load>,
    /// Of the protocol check.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cases: Vec<Case>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Case {
    pub name: String,
    /// Of `docs/dev/dimse/`.
    pub requirements: Vec<String>,
    /// How it should have ended, and how it did.
    pub expected: String,
    pub ended: String,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Warned {
    pub image: Object,
    /// Of the reply to C-STORE, such as "0xB000".
    pub status: String,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct NotAccepted {
    /// SOP class and transfer syntax.
    pub what: Text,
    pub images: usize,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Round {
    pub round: usize,
    /// The number of the image that was being sent when the kill command came.
    pub image: usize,
    /// How much of it was sent by then.
    pub percent: usize,
    /// Whether the rest of that image waited until the PACS was dead. Otherwise we kept
    /// sending.
    pub waited: bool,
    /// How much of the last image was sent when the connection broke. The PACS may have
    /// read less of it.
    pub last_percent: usize,
    /// Before it was dead.
    pub confirmed: usize,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Load {
    /// How many send at the same time.
    pub scanners: usize,
    /// From all of them together.
    pub images: usize,
    /// Of the pixels of one image.
    pub image_bytes: usize,
    pub confirmed: usize,
    /// Scanners that were told to try again later, which a PACS may do.
    pub turned_away: usize,
    /// `None` if the check ended before it knew.
    pub lost: Option<usize>,
    pub changed: Option<usize>,
    /// `None` if nothing was confirmed.
    pub speed: Option<Speed>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Speed {
    /// Until the last image was confirmed.
    pub seconds: f64,
    pub images_per_second: f64,
    /// From the start of an image to its confirmation: what half of the images, 95% of
    /// them, and all of them took at most.
    pub median_ms: f64,
    pub within_95_ms: f64,
    pub worst_ms: f64,
}

impl fmt::Display for Load {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let Self {
            images, confirmed, ..
        } = self;
        write!(f, "confirmed {confirmed} of {images} images")?;
        let Some(speed) = &self.speed else {
            return Ok(());
        };
        write!(
            f,
            " in {:.1} s, {:.1} per second. Delay per image: median {} ms, 95% within {} ms, \
             worst {} ms",
            speed.seconds,
            speed.images_per_second,
            speed.median_ms.floor(),
            speed.within_95_ms.floor(),
            speed.worst_ms.floor()
        )
    }
}

/// Something that the PACS got wrong. Problems that have everything in common but the
/// object, the values and the message are most likely the same one. The views group them in
/// `report/groups.rs`.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Problem {
    pub kind: ProblemKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stage: Option<Stage>,
    pub doing: Doing,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub object: Option<Object>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attribute: Option<Attribute>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected: Option<Text>,
    /// An empty text is a value that came back empty.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub received: Option<Text>,
    /// Whether there are no values here because they are about a patient.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_private: bool,
    /// Of the reply, such as "0xA700".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// How many it is about, if they aren't problems of their own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub images: Option<usize>,
    /// What failed, followed by its causes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub error: Vec<Text>,
    /// For people. It says everything except for the stage.
    pub message: Text,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProblemKind {
    /// The PACS refused an image.
    Refused,
    /// It confirmed none of the images.
    NothingConfirmed,
    /// Sending images ended early.
    BrokeOff,
    /// A query ended in an error.
    QueryFailed,
    /// A query ended with a failure status.
    FailureStatus,
    /// Answers didn't say that the PACS doesn't support every key of the query.
    HiddenUnsupportedKey,
    Missing,
    /// Nobody asked for it.
    Extra,
    Repeated,
    Unreadable,
    WrongValue,
    /// Different in a way that has no short value, such as in pixels.
    WrongContent,
    MissingAttribute,
    AddedAttribute,
    WrongCounts,
    /// Images didn't come with their series, but do come one by one.
    LeftOut,
    /// The PACS never connected to us to send images.
    NeverConnected,
    /// A case of the protocol check ended in another way.
    WrongEnding,
    /// The PACS broke a rule for the bytes that it sends.
    BrokenRule,
}

/// The part of a check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    /// A few images, before it gets harder.
    Rehearsal,
    /// Each with a crash. They count from 1.
    Round(usize),
    /// So many scanners at once.
    Scanners(usize),
    /// Everything again, at the end.
    Recheck,
}

/// Such as "finding" and "all series of study 2.25.1".
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Doing {
    pub action: Action,
    pub what: Text,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Object {
    pub level: Level,
    /// For a patient, that of one of their studies. `None` if we don't know the patient.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uid: Option<Text>,
    /// Which real image it is or belongs to, if any, such as "ct-jpeg-lossless".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub real_image: Option<String>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Attribute {
    /// Such as "(0020,000D)".
    pub tag: String,
    /// Such as "StudyInstanceUID". The tag again if it has no name.
    pub name: String,
}

/// An accepted difference that came up.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Accepted {
    pub kind: AcceptedKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<Level>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attribute: Option<Attribute>,
    /// What it is about, if it isn't an attribute.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub what: Option<String>,
    /// How often it came up. Several queries can find it in the same object.
    pub times: usize,
    pub why: String,
}

impl Results {
    pub fn new(pacs: Vec<Pacs>) -> Self {
        Self {
            format: FORMAT,
            started: Timestamp::now(),
            harness: Harness {
                version: env!("CARGO_PKG_VERSION").to_owned(),
                is_release_build: !cfg!(debug_assertions),
            },
            machine: Machine::this(),
            pacs,
        }
    }

    /// Replaces the file as a whole, so that there never is a part of one.
    pub fn save(&self, path: &Path) -> Result<(), Error> {
        let part = path.with_file_name(format!("{}.part", Uuid::new_v4()));
        let save = || {
            let json = serde_json::to_vec_pretty(self)?;
            if let Some(dir) = path.parent() {
                fs::create_dir_all(dir)?;
            }
            let mut file = File::create(&part)?;
            file.write_all(&json)?;
            file.sync_all()?;
            fs::rename(&part, path)
        };
        save()
            .inspect_err(|_| {
                // The first error is the one that matters.
                let _ = fs::remove_file(&part);
            })
            .context(SaveResultsSnafu { path })
    }

    pub fn read(path: &Path) -> Result<Self, Error> {
        #[derive(Deserialize)]
        struct Format {
            format: u32,
        }

        let json = fs::read(path).context(ReadResultsSnafu { path })?;
        // Before the rest, which can be anything in another version.
        let Format { format } = serde_json::from_slice(&json)
            .map_err(io::Error::from)
            .context(ReadResultsSnafu { path })?;
        ensure!(
            format == FORMAT,
            UnknownFormatSnafu {
                path,
                format,
                known: FORMAT
            }
        );
        serde_json::from_slice(&json)
            .map_err(io::Error::from)
            .context(ReadResultsSnafu { path })
    }
}

impl Machine {
    fn this() -> Self {
        let parts = RefreshKind::nothing()
            .with_cpu(CpuRefreshKind::nothing())
            .with_memory(MemoryRefreshKind::nothing().with_ram());
        let system = System::new_with_specifics(parts).ok();
        let cpus = system.as_ref().map(System::cpus);
        let model = cpus.and_then(|cpus| Some(cpus.first()?.brand().trim()));
        Self {
            cpu: model.filter(|cpu| !cpu.is_empty()).map(str::to_owned),
            cores: cpus.map(<[_]>::len),
            memory_bytes: system.as_ref().map(System::total_memory),
            os: System::long_os_version().ok(),
        }
    }
}

impl Check {
    /// To save before it starts, so that a run that is stopped doesn't look like one that
    /// was fine.
    pub fn unfinished(settings: Settings, private: &Private) -> Self {
        let error = vec![private.text("the harness was stopped before the check ended")];
        Self {
            settings,
            started: Timestamp::now(),
            seconds: 0.0,
            outcome: Outcome::CouldNotFinish { error },
            numbers: Numbers::default(),
            problems: Vec::new(),
            accepted: Vec::new(),
        }
    }
}

impl Problem {
    pub fn new(difference: &Difference, stage: Option<Stage>, private: &Private) -> Self {
        use compare::{Problem as P, Wrong};

        let object = |object| Some(Object::new(object, private));
        let empty = Self {
            kind: ProblemKind::Missing,
            stage,
            doing: Doing {
                action: difference.doing.action,
                what: private.text(&difference.doing.what),
            },
            object: None,
            attribute: None,
            expected: None,
            received: None,
            is_private: false,
            status: None,
            images: None,
            error: Vec::new(),
            // A chain of errors ends with an empty line.
            message: private.text(difference.to_string().trim_end()),
        };
        match &difference.problem {
            P::Refused { image, status, .. } => Self {
                kind: ProblemKind::Refused,
                object: object(image),
                status: Some(hex(*status)),
                ..empty
            },
            P::NothingConfirmed { .. } => Self {
                kind: ProblemKind::NothingConfirmed,
                ..empty
            },
            P::BrokeOff { error } => Self {
                kind: ProblemKind::BrokeOff,
                error: chain(error, private),
                ..empty
            },
            P::Failed { error } => Self {
                kind: ProblemKind::QueryFailed,
                error: chain(error, private),
                ..empty
            },
            P::Status { status } => Self {
                kind: ProblemKind::FailureStatus,
                status: Some(hex(*status)),
                ..empty
            },
            P::HiddenUnsupportedKey { .. } => Self {
                kind: ProblemKind::HiddenUnsupportedKey,
                status: Some(hex(0xFF00)),
                ..empty
            },
            P::Missing { object: it } => Self {
                kind: ProblemKind::Missing,
                object: object(it),
                ..empty
            },
            P::Extra { object: it } => Self {
                kind: ProblemKind::Extra,
                object: object(it),
                ..empty
            },
            P::Repeated { object: it } => Self {
                kind: ProblemKind::Repeated,
                object: object(it),
                ..empty
            },
            P::Unreadable { object: it, error } => Self {
                kind: ProblemKind::Unreadable,
                object: object(it),
                error: chain(error, private),
                ..empty
            },
            P::Value {
                object: it,
                tag,
                got,
                expected,
            } => {
                let is_private = is_private(*tag);
                let value = |value: &str| (!is_private).then(|| private.text(value));
                Self {
                    kind: match got {
                        None => ProblemKind::MissingAttribute,
                        Some(_) => ProblemKind::WrongValue,
                    },
                    object: object(it),
                    attribute: Some(Attribute::new(*tag)),
                    expected: value(expected),
                    received: got.as_deref().and_then(value),
                    is_private,
                    ..empty
                }
            }
            P::Attribute {
                object: it,
                tag,
                wrong,
            } => Self {
                kind: match wrong {
                    Wrong::Missing => ProblemKind::MissingAttribute,
                    Wrong::Added => ProblemKind::AddedAttribute,
                    Wrong::Different | Wrong::Bytes { .. } => ProblemKind::WrongContent,
                },
                object: object(it),
                attribute: Some(Attribute::new(*tag)),
                ..empty
            },
            P::Counts {
                counts, arrived, ..
            } => Self {
                kind: ProblemKind::WrongCounts,
                expected: Some(private.text(&format!("{arrived} images"))),
                received: Some(private.text(&counts.to_string())),
                ..empty
            },
            P::LeftOut { images } => Self {
                kind: ProblemKind::LeftOut,
                images: Some(*images),
                ..empty
            },
            P::NeverConnected { images, .. } => Self {
                kind: ProblemKind::NeverConnected,
                images: Some(*images),
                ..empty
            },
            P::Ending {
                ending, expected, ..
            } => Self {
                kind: ProblemKind::WrongEnding,
                expected: Some(private.text(&expected.to_string())),
                received: Some(private.text(&ending.to_string())),
                ..empty
            },
            P::Rule { .. } => Self {
                kind: ProblemKind::BrokenRule,
                ..empty
            },
        }
    }
}

impl Object {
    pub fn new(name: &find::Name, private: &Private) -> Self {
        Self {
            level: name.level,
            uid: name.uid.as_deref().map(|uid| private.text(uid)),
            real_image: name.kind.map(str::to_owned),
        }
    }
}

impl Attribute {
    fn new(tag: Tag) -> Self {
        Self {
            tag: tag.to_string(),
            name: attribute_name(tag),
        }
    }
}

impl Accepted {
    pub fn new(accepted: &pacs::Accepted, times: usize) -> Self {
        Self {
            kind: accepted.kind,
            level: accepted.level,
            attribute: accepted.tag.map(Attribute::new),
            what: accepted.what.map(str::to_owned),
            times,
            why: accepted.kind.why().to_owned(),
        }
    }
}

pub fn hex(status: u16) -> String {
    format!("0x{status:04X}")
}

/// What the error says, followed by its causes.
pub fn chain(error: &(dyn StdError + 'static), private: &Private) -> Vec<Text> {
    CleanedErrorText::new(error)
        .map(|(_, text, _)| text)
        .filter(|text| !text.is_empty())
        .map(|text| private.text(&text))
        .collect()
}
