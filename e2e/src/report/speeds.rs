//! Which speeds may be compared.

use super::{Kind, Report, Run, Status};
use crate::results::{Load, Machine, Settings};

/// What a speed depends on besides the PACS. We only compare speeds if all of it is the
/// same.
#[derive(Debug, PartialEq)]
pub struct Conditions<'a> {
    pub machine: &'a Machine,
    /// The file, if that doesn't say enough about the machine to know it in another one.
    unknown_machine: Option<usize>,
    pub is_release_build: bool,
    pub image_bytes: usize,
    /// The first images of an association are slower, so it matters how many follow.
    pub images_per_scanner: u16,
}

pub struct Speeds<'a> {
    pub conditions: Conditions<'a>,
    pub series: Vec<Series<'a>>,
}

/// The speeds of a single run.
pub struct Series<'a> {
    /// That of the PACS, with a number if it has several runs here.
    pub name: String,
    /// For the color. The position of the PACS in the list of those we know.
    pub pacs: usize,
    pub status: Status,
    pub loads: Vec<&'a Load>,
    row: usize,
}

impl Series<'_> {
    /// Whether the PACS lost none of the images that this is about. Otherwise it may be
    /// fast because it skips work.
    pub fn is_sound(load: &Load) -> bool {
        load.confirmed == load.images && load.lost == Some(0) && load.changed == Some(0)
    }
}

impl<'a> Speeds<'a> {
    /// One for each set of conditions.
    pub fn of(report: &Report<'a>) -> Vec<Self> {
        let mut all = Vec::<Self>::new();
        for (number, row) in report.rows.iter().enumerate() {
            for run in row.runs(Kind::Load) {
                let loads = &run.check.numbers.loads;
                let mut sizes = Vec::from_iter(loads.iter().map(|load| load.image_bytes));
                sizes.sort_unstable();
                sizes.dedup();
                for size in sizes {
                    let conditions = Conditions::of(report, run, size);
                    let loads = loads.iter().filter(|load| load.image_bytes == size);
                    let series = Series {
                        name: row.name.clone(),
                        pacs: row.pacs.name as usize,
                        status: run.status,
                        loads: loads.collect(),
                        row: number,
                    };
                    match all.iter_mut().find(|it| it.conditions == conditions) {
                        Some(speeds) => speeds.series.push(series),
                        None => all.push(Self {
                            conditions,
                            series: vec![series],
                        }),
                    }
                }
            }
        }
        for speeds in &mut all {
            for row in 0..report.rows.len() {
                let same = speeds.series.iter_mut().filter(|it| it.row == row);
                let same = Vec::from_iter(same);
                if same.len() > 1 {
                    for (number, series) in (1..).zip(same) {
                        series.name = format!("{} run {number}", series.name);
                    }
                }
            }
        }
        all
    }

    /// The numbers of scanners that any of them was tested with.
    pub fn scanners(&self) -> Vec<usize> {
        let loads = self.series.iter().flat_map(|series| &series.loads);
        let mut scanners = Vec::from_iter(loads.map(|load| load.scanners));
        scanners.sort_unstable();
        scanners.dedup();
        scanners
    }
}

impl<'a> Conditions<'a> {
    pub fn is_same_machine(&self, other: &Self) -> bool {
        (self.machine, self.unknown_machine) == (other.machine, other.unknown_machine)
    }

    fn of(report: &Report, run: &Run<'a>, image_bytes: usize) -> Self {
        let Machine {
            cpu,
            cores,
            memory_bytes,
            os,
        } = &run.results.machine;
        let is_known = cpu.is_some() && cores.is_some() && memory_bytes.is_some() && os.is_some();
        let mut files = report.results.iter();
        let file = files.position(|results| std::ptr::eq(results, run.results));
        Self {
            machine: &run.results.machine,
            unknown_machine: file.filter(|_| !is_known),
            is_release_build: run.results.harness.is_release_build,
            image_bytes,
            images_per_scanner: match run.check.settings {
                Settings::Load {
                    images_per_scanner, ..
                } => images_per_scanner,
                _ => 0,
            },
        }
    }
}
