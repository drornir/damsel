//! A fake PACS that takes several associations at once, can crash, and gets one thing
//! wrong.

use std::{
    cell::RefCell,
    io::{Read, Write},
    net::{Shutdown, SocketAddr},
    sync::Mutex,
    time::Duration,
};

use super::*;
use control::Control;

/// What the PACS gets wrong, if anything.
#[derive(Clone, Copy)]
pub struct Faults {
    /// Stores an image, and returns the status to reply with. `None` aborts the
    /// association.
    pub store: fn(&mut Vec<Stored>, Image) -> Option<u16>,
    /// How long it takes to store an image, without keeping others waiting.
    pub delay: fn(&Image) -> Duration,
    /// How many associations may store images at the same time, and the result to reject
    /// the others with: 1 is permanent, 2 is temporary.
    pub limit: Option<(usize, u8)>,
    /// Changes what it has when it is killed.
    pub crash: fn(&mut Vec<Stored>),
    /// Stores an image that it hasn't confirmed yet when it is killed.
    pub interrupt: fn(&mut Vec<Stored>, Image),
    /// Changes what it sends when asked for a series.
    pub move_series: fn(&mut Vec<Image>),
    pub kill: Kill,
    /// How long after the start command it is back.
    pub back_after: Option<Duration>,
    /// Breaks a connection to the harness when it is killed.
    pub hangs_up: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kill {
    Works,
    /// The command says that it failed, though the PACS is dead.
    WorksButFails,
    DoesNothing,
    Fails,
}

pub const NO_FAULTS: Faults = Faults {
    store: |images, image| {
        images.retain(|it| it.image.instance_uid != image.instance_uid);
        keep(images, image);
        Some(0)
    },
    delay: |_| Duration::ZERO,
    limit: None,
    crash: |_| {},
    interrupt: |_, _| {},
    move_series: |_| {},
    kill: Kill::Works,
    back_after: Some(Duration::ZERO),
    hangs_up: false,
};

pub struct Stored {
    pub image: Image,
    pub file: File,
}

#[derive(Clone, Copy, PartialEq)]
pub enum File {
    Whole,
    /// It can't send any series or image that this is asked for with.
    Gone,
    /// It has heard of the image, but doesn't send it.
    Unlisted,
}

pub fn keep(images: &mut Vec<Stored>, image: Image) {
    let file = File::Whole;
    images.push(Stored { image, file });
}

pub struct Archive {
    pub pacs: Pacs,
    pub receiver: Receiver,
    pub shared: Arc<Shared>,
}

pub struct Shared {
    faults: Faults,
    /// Where it sends images to.
    harness: Mutex<SocketAddr>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    images: Vec<Stored>,
    connections: Vec<TcpStream>,
    /// The number of associations that store images, if there is a limit.
    storing: usize,
    life: Life,
    kills: usize,
    interrupted: usize,
}

#[derive(Default, Clone, Copy, PartialEq)]
enum Life {
    #[default]
    Running,
    /// Takes images, but doesn't confirm them anymore.
    Dying,
    Dead,
}

impl Archive {
    pub fn start(faults: Faults) -> Self {
        let receiver = Receiver::listen(&pacs(String::new()), "127.0.0.1:0").unwrap();
        let (pacs, shared) = Shared::start(faults, receiver.addr);
        Self {
            pacs,
            receiver,
            shared,
        }
    }

    /// How often it was killed, and how many whole images it got without confirming them.
    pub fn kills(&self) -> (usize, usize) {
        let state = self.shared.state.lock().unwrap();
        (state.kills, state.interrupted)
    }
}

impl Shared {
    pub fn start(faults: Faults, harness: SocketAddr) -> (Pacs, Arc<Self>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let shared = Arc::new(Self {
            faults,
            harness: Mutex::new(harness),
            state: Mutex::default(),
        });
        let serving = shared.clone();
        thread::spawn(move || {
            for socket in listener.incoming() {
                let socket = socket.unwrap();
                let mut state = serving.state.lock().unwrap();
                if state.life == Life::Dead {
                    continue;
                }
                state.connections.push(socket.try_clone().unwrap());
                let harness = moves::harness(*serving.harness.lock().unwrap());
                let shared = serving.clone();
                // It fails when the connection breaks, as in a crash.
                thread::spawn(move || shared.accept(socket, &harness).ok());
            }
        });
        (pacs(addr), shared)
    }

    pub fn send_to(&self, harness: SocketAddr) {
        *self.harness.lock().unwrap() = harness;
    }

    /// Turns it on or off, without what happens in a crash.
    pub fn switch(&self, is_on: bool) {
        let life = if is_on { Life::Running } else { Life::Dead };
        self.state.lock().unwrap().life = life;
    }

    /// How many images it has.
    pub fn len(&self) -> usize {
        self.state.lock().unwrap().images.len()
    }

    pub fn clear(&self) {
        self.state.lock().unwrap().images.clear();
    }

    fn accept(&self, mut socket: TcpStream, harness: &Pacs) -> Result<(), association::Error> {
        let Some((limit, result)) = self.faults.limit else {
            return self.serve(socket, harness);
        };
        let mut request = [0; 4096];
        let length = socket.peek(&mut request).unwrap();
        let sop_class = known_set::SOP_CLASS.as_bytes();
        let mut parts = request[..length].windows(sop_class.len());
        if !parts.any(|part| part == sop_class) {
            return self.serve(socket, harness);
        }
        let mut state = self.state.lock().unwrap();
        if state.storing == limit {
            drop(state);
            // A-ASSOCIATE-RJ, because the local limit is exceeded.
            socket.read_exact(&mut request[..length]).unwrap();
            socket
                .write_all(&[3, 0, 0, 0, 0, 4, 0, result, 3, 2])
                .unwrap();
            return Ok(());
        }
        state.storing += 1;
        drop(state);
        let served = self.serve(socket, harness);
        self.state.lock().unwrap().storing -= 1;
        served
    }

    fn serve(&self, socket: TcpStream, harness: &Pacs) -> Result<(), association::Error> {
        let mut association = try_accept(socket)?;
        while let Some((request, dataset)) = try_receive(&mut association)? {
            let command: u16 = request.get(tags::COMMAND_FIELD).unwrap().to_int().unwrap();
            if command == 0x0020 {
                for answer in self.find(&dataset) {
                    let data = reply(&request, 0xFF00, Some(&answer));
                    association.send(&Pdu::PData { data })?;
                }
                let data = reply(&request, 0, None);
                association.send(&Pdu::PData { data })?;
                continue;
            }
            let data = match text(&request, tags::MOVE_DESTINATION) {
                None => match self.store(stored(&request, dataset)) {
                    Some(status) => reply(&request, status, None),
                    None => return association.abort(),
                },
                Some(_) => self.send(&request, &dataset, harness),
            };
            association.send(&Pdu::PData { data })?;
        }
        Ok(())
    }

    fn find(&self, query: &InMemDicomObject) -> Vec<Vec<u8>> {
        let state = self.state.lock().unwrap();
        let images = Vec::from_iter(state.images.iter().map(|it| &it.image.dataset));
        let answers = liar::answers(&images, query).into_iter();
        let encode = |answer| charset::encode(&answer, &IMPLICIT_VR_LITTLE_ENDIAN, "test");
        answers.map(|answer| encode(answer).unwrap()).collect()
    }

    fn store(&self, image: Image) -> Option<u16> {
        thread::sleep((self.faults.delay)(&image));
        let state = &mut *self.state.lock().unwrap();
        match state.life {
            Life::Running => (self.faults.store)(&mut state.images, image),
            Life::Dying => {
                state.interrupted += 1;
                (self.faults.interrupt)(&mut state.images, image);
                None
            }
            Life::Dead => None,
        }
    }

    fn send(
        &self,
        request: &InMemDicomObject,
        identifier: &InMemDicomObject,
        harness: &Pacs,
    ) -> Vec<PDataValue> {
        let state = self.state.lock().unwrap();
        let asked = state
            .images
            .iter()
            .filter(|it| it.file != File::Unlisted && is_asked_for(&it.image.dataset, identifier));
        // A PACS may also fail when it has nothing to send.
        let can_send =
            asked.clone().next().is_some() && asked.clone().all(|it| it.file == File::Whole);
        let mut images: Vec<_> = asked.map(|it| it.image.clone()).collect();
        drop(state);
        if text(identifier, tags::QUERY_RETRIEVE_LEVEL).as_deref() == Some("SERIES") {
            (self.faults.move_series)(&mut images);
        }
        let status = if can_send {
            0
        } else {
            images.clear();
            0xC000
        };
        if !images.is_empty() {
            store::store(harness, &mut images).unwrap();
        }
        let count = images.len().try_into().unwrap();
        let counts = [(tags::NUMBER_OF_COMPLETED_SUBOPERATIONS, count)];
        reply_with(request, status, &counts, None)
    }
}

impl Control for Archive {
    fn kill(&self) -> Result<(), Error> {
        self.shared.kill()
    }

    fn start(&self) -> Result<(), Error> {
        self.shared.start_again();
        Ok(())
    }
}

impl Shared {
    pub fn kill(&self) -> Result<(), Error> {
        let Self {
            faults,
            harness,
            state,
        } = self;
        match faults.kill {
            Kill::DoesNothing => return Ok(()),
            Kill::Fails => return fail(),
            Kill::Works | Kill::WorksButFails => {}
        }
        if faults.hangs_up {
            moves::hang_up(moves::harness(*harness.lock().unwrap()));
        }
        state.lock().unwrap().life = Life::Dying;
        // Long enough for an image to come in.
        thread::sleep(Duration::from_millis(100));
        let mut state = state.lock().unwrap();
        state.life = Life::Dead;
        state.kills += 1;
        (faults.crash)(&mut state.images);
        for connection in state.connections.drain(..) {
            // It may be closed already.
            let _ = connection.shutdown(Shutdown::Both);
        }
        match faults.kill {
            Kill::WorksButFails => fail(),
            _ => Ok(()),
        }
    }

    pub fn start_again(self: &Arc<Self>) {
        let shared = self.clone();
        if let Some(delay) = shared.faults.back_after {
            thread::spawn(move || {
                thread::sleep(delay);
                shared.switch(true);
            });
        }
    }
}

fn fail() -> Result<(), Error> {
    let (kill, start) = ("exit 3".to_owned(), String::new());
    Commands { kill, start }.kill()
}

/// What the harness says about the PACS.
#[derive(Debug)]
pub struct Said {
    /// Every line, in order.
    pub all: Vec<String>,
    pub fine: Vec<String>,
    /// Without how often it happened.
    pub wrong: Vec<String>,
    /// If it ended in another way than with the number of things that are wrong.
    pub error: Option<Error>,
    /// The results, as a view gets them.
    pub check: results::Check,
}

/// Runs a check, and sorts what it says. It has to fail exactly when something is wrong,
/// and no line may have the name or the ID of a patient.
pub fn listen(
    pacs: &Pacs,
    settings: Settings,
    check: impl FnOnce(&mut Output) -> Result<(), Error>,
) -> Said {
    let lines = RefCell::new(Vec::new());
    let say = |line: String| lines.borrow_mut().push(plain(&line));
    let mut output = Output::new(pacs, &say);
    let result = check(&mut output);
    let check = saved::save_check(output, settings, &result);
    let (mut fine, mut wrong, mut count) = (Vec::new(), Vec::new(), 0);
    let mut all = lines.into_inner();
    for line in &mut all {
        assert!(!line.contains("FAKE-") && !line.contains("FAKE^"), "{line}");
        *line = line.strip_prefix("dcm4chee: ").unwrap().to_owned();
        let line = line.clone();
        let parts = [
            "round ",
            "were told to try again later",
            "stopped here",
            "checking ",
            " images confirmed, ",
            " images in ",
            "confirmed 0 of ",
        ];
        if parts.iter().any(|part| line.contains(part)) {
            fine.push(line);
        } else if let Some((before, what)) = line.split_once(" times, such as: ") {
            let (about, times) = before.rsplit_once(' ').unwrap_or(("", before));
            count += times.parse::<usize>().unwrap();
            wrong.push(format!("{about} {what}").trim().to_owned());
        } else {
            count += 1;
            wrong.push(line);
        }
    }
    let error = match result {
        Err(Error::Differences { count: failed, .. }) => {
            assert_eq!(failed, count, "{wrong:?}");
            assert_ne!(failed, 0);
            None
        }
        Err(error) => Some(error),
        Ok(()) => {
            assert!(wrong.is_empty(), "{wrong:?}");
            None
        }
    };
    assert_eq!(check.problems.len(), count, "{wrong:?}");
    for problem in &check.problems {
        let message = problem.message.to_string();
        assert!(!message.contains("FAKE-") && !message.contains("FAKE^"));
    }
    for line in &wrong {
        let is_it = |it: &results::Problem| line.trim_end().ends_with(&it.message.to_string());
        assert!(check.problems.iter().any(is_it), "{line}");
    }
    Said {
        all,
        fine,
        wrong,
        error,
        check,
    }
}

/// Makes the pixels half as long.
pub fn cut_in_half(image: &mut Image) {
    image.dataset.update_value(tags::PIXEL_DATA, |pixels| {
        pixels.truncate(8192); // of 16 bits
    });
}
