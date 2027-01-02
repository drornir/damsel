//! Bar charts as plain SVG, so that the page needs no scripts.

use maud::{Html, html};

use super::rounded;

/// Of the whole chart. Narrow enough for a phone to show the text at its full size.
const WIDTH: f64 = 360.0;
/// Of one line, and of the heading over some of them.
const LINE: f64 = 20.0;
const HEADING: f64 = 24.0;
/// Room for the number after a mark.
const VALUE: f64 = 44.0;
/// About the width of a character.
const LETTER: f64 = 7.0;

/// Lines with a common heading.
pub struct Block {
    pub heading: String,
    pub lines: Vec<Line>,
}

pub struct Line {
    pub label: String,
    /// The CSS class that gives the color.
    pub color: &'static str,
    /// Shown when pointing at the line.
    pub tooltip: String,
    pub mark: Mark,
}

pub enum Mark {
    Bar(f64),
    /// A dot, a line from there, and a ring. The number is that of the ring.
    Range(f64, f64),
    /// Why there is nothing to draw.
    Nothing(&'static str),
}

impl Mark {
    /// The number to show.
    fn value(&self) -> Option<f64> {
        match *self {
            Self::Bar(value) | Self::Range(_, value) => Some(value),
            Self::Nothing(_) => None,
        }
    }
}

/// `name` is for who can't see the chart.
pub fn chart(name: &str, blocks: &[Block]) -> Html {
    let lines = || blocks.iter().flat_map(|block| &block.lines);
    let longest = lines().map(|line| line.label.chars().count()).max();
    let left = (longest.unwrap_or(0) as f64 * LETTER + 8.0).min(WIDTH / 2.0);
    let ticks = ticks(
        lines()
            .filter_map(|line| line.mark.value())
            .fold(0.0, f64::max),
    );
    let end = ticks.last().copied().unwrap_or(1.0);
    let at = |value: f64| left + (value / end).clamp(0.0, 1.0) * (WIDTH - VALUE - left);

    let mut top = 0.0;
    let drawn = blocks.iter().map(|block| {
        let heading = top;
        top += HEADING;
        let lines = Vec::from_iter(block.lines.iter().map(|line| {
            top += LINE;
            (line, top - LINE / 2.0)
        }));
        (heading, block, lines)
    });
    let drawn = Vec::from_iter(drawn);
    let bottom = top + 4.0;

    html! {
        svg viewBox=(format!("0 0 {WIDTH} {}", bottom + 20.0)) role="img" aria-label=(name) {
            g class="grid" {
                @for &tick in &ticks {
                    line x1=(px(at(tick))) x2=(px(at(tick))) y1=(px(HEADING)) y2=(px(bottom))
                        class=[(tick == 0.0).then_some("zero")] {}
                    text x=(px(at(tick))) y=(px(bottom + 14.0)) text-anchor="middle" {
                        (tick_label(tick))
                    }
                }
            }
            @for (heading, block, lines) in &drawn {
                text class="heading" x="0" y=(px(heading + 16.0)) { (block.heading) }
                @for (line, middle) in lines {
                    g class=(line.color) {
                        title { (line.tooltip) }
                        // Easier to point at than the mark.
                        rect class="target" x="0" y=(px(middle - LINE / 2.0))
                            width=(px(WIDTH)) height=(px(LINE)) {}
                        text x="0" y=(px(middle + 4.0)) { (line.label) }
                        (mark(&line.mark, &at, *middle))
                    }
                }
            }
        }
    }
}

fn mark(mark: &Mark, at: &impl Fn(f64) -> f64, middle: f64) -> Html {
    let value = |value: f64, gap: f64| {
        html! {
            text class="value" x=(px(at(value) + gap)) y=(px(middle + 4.0)) { (rounded(value)) }
        }
    };
    match *mark {
        Mark::Bar(to) => html! {
            path class="mark" d=(bar(at(0.0), at(to), middle)) {}
            (value(to, 6.0))
        },
        Mark::Range(from, to) => html! {
            line class="range" x1=(px(at(from))) x2=(px(at(to))) y1=(px(middle)) y2=(px(middle)) {}
            circle class="ring" cx=(px(at(to))) cy=(px(middle)) r="4" {}
            circle class="mark" cx=(px(at(from))) cy=(px(middle)) r="4" {}
            (value(to, 10.0))
        },
        Mark::Nothing(why) => html! {
            text class="nothing" x=(px(at(0.0) + 6.0)) y=(px(middle + 4.0)) { (why) }
        },
    }
}

/// Square at the start, and round at the end.
fn bar(from: f64, to: f64, middle: f64) -> String {
    let round = (to - from).min(4.0);
    let (top, bottom) = (middle - 7.0, middle + 7.0);
    format!(
        "M{} {top}H{}Q{to:.1} {top} {to:.1} {}V{}Q{to:.1} {bottom} {} {bottom}H{}Z",
        px(from),
        px(to - round),
        px(top + round),
        px(bottom - round),
        px(to - round),
        px(from),
    )
}

/// Round numbers from 0 to at least the largest value.
fn ticks(largest: f64) -> Vec<f64> {
    if largest <= 0.0 {
        return vec![0.0, 1.0];
    }
    let power = 10_f64.powf((largest / 4.0).log10().floor());
    let steps = [1.0, 2.0, 5.0, 10.0].map(|step| step * power);
    let step = steps.into_iter().find(|step| step * 4.0 >= largest);
    let step = step.unwrap_or(largest);
    let mut ticks = vec![0.0];
    while let Some(&last) = ticks.last()
        && last < largest
        && ticks.len() <= 5
    {
        ticks.push(f64::from(u32::try_from(ticks.len()).unwrap_or(0)) * step);
    }
    ticks
}

/// Small ones need their decimals: 0.5 isn't 1.
fn tick_label(tick: f64) -> String {
    format!("{}", (tick * 1000.0).round() / 1000.0)
}

fn px(number: f64) -> String {
    format!("{number:.1}")
}
