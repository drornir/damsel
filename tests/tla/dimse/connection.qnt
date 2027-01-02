/// Two systems on one DICOM connection, each with its program, its timer and its end of the
/// TCP connection. Both follow state_machine.qnt.
///
/// Start with the example runs at the end. Then read `step`, which says what may happen next:
/// the checker tries every order of that. Each `invariant` must hold at every moment.
///
/// New to Quint? `x'` is x after the step. `nondet x = S.oneOf()` tries every x in S. `any`
/// takes one of several steps, `all` needs all of its lines. `{ ...side, timer: true }` is a
/// copy of `side` with another timer. `a implies b` only asks for b if a is true.
///
/// What it leaves out:
///
/// - Time. A timer that runs can run out at any moment.
/// - A send that waits, because the other side doesn't read. DIMSE-CON-030 forbids that.
/// - What is in a PDU: messages, sources and reasons of aborts, lengths.
/// - A side that sends forever, and more than one PDU out of turn.
module connection {
  import state_machine.* from "./state_machine"

  /// How many P-DATA-TFs each side may send. Without a limit the runs never end.
  pure val MAX_DATA = 2

  // ---------------------------------------------------------------- What there is

  /// One side's end of the TCP connection.
  type Socket = Unused | Dialing | Connected | Closed

  /// What a program knows about its association. After a release, one side had the last word:
  /// it `Answered`, and never learns whether that arrived. The other one `WasReleased`.
  type Program =
    | NoAssociation | Opening | InAssociation | AskedToRelease
    | WasRejected | WasReleased | Answered | WasAborted | WasBroken

  type Side = {
    state: int,         // 6 is Sta6
    socket: Socket,
    timer: bool,        // whether ARTIM runs
    sent: List[Pdu],    // what the other side hasn't read yet, oldest first
    program: Program,
    dataSent: int,
    dataGot: int,
  }

  /// `WasReset`: one side closed without reading everything, so TCP threw away what was
  /// still on its way, and told the other side. `Dead`: nothing arrives any more, and maybe
  /// nobody is told.
  type Network = Works | WasReset | Dead

  /// What can spoil a run. Some invariants hold only without it.
  type Trouble =
    | CouldNotConnect | NetworkDied | ArtimRanOut | WrongPduCame
    | ProgramAborted    // also if one of our own timeouts ran out
    | ProgramLeft       // it aborted in Sta2 or Sta13, so without an A-ABORT. DIMSE-CON-007

  var sides: Role -> Side
  var network: Network
  var troubles: Set[Trouble]

  val vars = (sides, network, troubles)

  pure val ROLES = Set(Requester, Acceptor)
  pure val PDUS = Set(
    AssociateRq, OtherVersionRq, AssociateAc, AssociateRj, Data, ReleaseRq, ReleaseRp, AbortPdu,
    InvalidPdu)

  pure def otherThan(role: Role): Role = if (role == Requester) Acceptor else Requester

  // ---------------------------------------------------------------- What an event does

  /// Carries out one part of an action.
  pure def carryOut(side: Side, do: Do): Side = match do {
    | Dial => { ...side, socket: Dialing }
    | TakeConnection => { ...side, socket: Connected }
    | Close => { ...side, socket: Closed }
    | StartTimer => { ...side, timer: true }
    | StopTimer => { ...side, timer: false }
    | Send(pdu) => { ...side, sent: side.sent.append(pdu) }
    | Tell(news) => match news {
        | RequestCame => { ...side, program: Opening }
        | AcCame => { ...side, program: InAssociation }
        | DataCame => { ...side, dataGot: side.dataGot + 1 }
        | ReleaseAsked => { ...side, program: AskedToRelease }
        | Rejected => { ...side, program: WasRejected }
        | Released => { ...side, program: WasReleased }
        | Aborted => { ...side, program: WasAborted }
        | Broke => { ...side, program: WasBroken }
      }
  }

  /// What is true as soon as the event happens, before the table says what to do.
  pure def noticed(side: Side, event: Event): Side = match event {
    | TcpIsOpen => { ...side, socket: Connected }
    | TcpClosed => { ...side, socket: Closed }
    | TimerRanOut => { ...side, timer: false }
    | SendData => { ...side, dataSent: side.dataSent + 1 }
    // The program knows what it did itself.
    | Open => { ...side, program: Opening }
    | Accept => { ...side, program: InAssociation }
    | Reject => { ...side, program: WasRejected }
    | AnswerRelease => if (side.state == 9) side else { ...side, program: Answered }
    | Abort => if (Set(2, 13).contains(side.state)) side else { ...side, program: WasAborted }
    | _ => side
  }

  pure def after(side: Side, role: Role, event: Event): Side = {
    pure val reaction = react(side.state, role, event)
    pure val changed = reaction.do.foldl(noticed(side, event), (now, do) => carryOut(now, do))
    { ...changed, state: reaction.next }
  }

  // ---------------------------------------------------------------- What may happen

  /// What a side's own socket, timer and program make possible, whatever the other side does.
  /// It doesn't look at the state, because the network doesn't either. Only the program is
  /// kept to what its state allows: otherwise it gets an error, and nothing changes.
  pure def couldCome(me: Side, role: Role, event: Event): bool = match event {
    | TcpIsOpen => me.socket == Dialing
    | TcpComesIn => me.socket == Unused and role == Acceptor
    | Got(_) => me.socket == Connected
    | TcpClosed => me.socket == Dialing or me.socket == Connected
    | TimerRanOut => me.timer
    | Open => me.socket == Unused and role == Requester
    | _ => actionFor(me.state, event) != "ignore"
  }

  /// Whether it may happen now, given the other side and the network.
  def mayHappen(role: Role, event: Event): bool = {
    val me = sides.get(role)
    val other = sides.get(otherThan(role))
    couldCome(me, role, event) and match event {
      | TcpIsOpen => network == Works
      // Even if the requester gave up by now: the connection may already wait to be taken.
      | TcpComesIn => other.socket != Unused
      | Got(pdu) => other.sent != [] and other.sent[0] == pdu
      | TcpClosed => or {
          me.socket == Dialing,
          network != Works,
          other.socket == Closed and other.sent == [],
        }
      | SendData => me.dataSent < MAX_DATA
      | _ => true
    }
  }

  pure def nothingOnItsWay(both: Role -> Side): Role -> Side =
    ROLES.mapBy(role => { ...both.get(role), sent: [] })

  action happens(role: Role, event: Event): bool = {
    val me = sides.get(role)
    val other = sides.get(otherThan(role))
    val isPdu = match event { | Got(_) => true | _ => false }
    val otherNow = if (isPdu) { ...other, sent: other.sent.tail() } else other
    val both = Map(role -> after(me, role, event), otherThan(role) -> otherNow)
    all {
      mayHappen(role, event),
      sides' = if (network == Works) both else nothingOnItsWay(both),
      network' = network,
      troubles' = match event {
        | Abort => troubles.union(Set(
            if (Set(2, 13).contains(me.state)) ProgramLeft else ProgramAborted))
        | TimerRanOut => troubles.union(Set(ArtimRanOut))
        | TcpClosed => if (me.socket == Dialing) troubles.union(Set(CouldNotConnect)) else troubles
        | _ => troubles
      },
    }
  }

  /// A side has a bug, or isn't who we think, and sends something out of turn. Once per run.
  action wrongPduComes(role: Role, pdu: Pdu): bool = all {
    not(troubles.contains(WrongPduCame)),
    sides.get(role).socket == Connected,
    network == Works,
    sides' = sides.setBy(role, me => after(me, role, Got(pdu))),
    network' = network,
    troubles' = troubles.union(Set(WrongPduCame)),
  }

  /// What was read before the network died has arrived, so it is enough to lose the rest.
  action networkDies = all {
    network == Works,
    ROLES.exists(role => Set(Dialing, Connected).contains(sides.get(role).socket)),
    sides' = nothingOnItsWay(sides),
    network' = Dead,
    troubles' = troubles.union(Set(NetworkDied)),
  }

  /// A side closed, and there is something that it didn't read.
  action tcpResets = all {
    network == Works,
    ROLES.exists(role => and {
      sides.get(role).socket == Closed,
      sides.get(otherThan(role)).socket == Connected,
      sides.get(otherThan(role)).sent != [],
    }),
    sides' = nothingOnItsWay(sides),
    network' = WasReset,
    troubles' = troubles,
  }

  action init = all {
    sides' = ROLES.mapBy(_ => {
      state: 1, socket: Unused, timer: false, sent: [],
      program: NoAssociation, dataSent: 0, dataGot: 0,
    }),
    network' = Works,
    troubles' = Set(),
  }

  action step = any {
    { nondet role = ROLES.oneOf() nondet event = EVENTS.oneOf() happens(role, event) },
    { nondet role = ROLES.oneOf() nondet pdu = PDUS.oneOf() wrongPduComes(role, pdu) },
    networkDies,
    tcpResets,
  }

  // ---------------------------------------------------------------- It always ends

  /// Why something happens sooner or later, and not only maybe.
  type Reason =
    | Arrives           // what was sent arrives, and a side sees that the other one closed
    | DeadIsNoticed     // a side sees that the network died. DIMSE-CON-024
    | ProgramAnswers    // in Sta3, Sta8, Sta9 and Sta12. Nothing limits how long it takes
    | Artim             // DIMSE-LIM-015
    | ConnectTimeout    // DIMSE-LIM-016
    | AnswerTimeout     // DIMSE-LIM-017
    | ReleaseTimeout    // DIMSE-LIM-018
    | IdleTimeout       // DIMSE-LIM-019, or the program itself ends the association

  /// What a side has by itself, without the network or the other side.
  pure val OWN = Set(
    ProgramAnswers, Artim, ConnectTimeout, AnswerTimeout, ReleaseTimeout, IdleTimeout)

  /// The timeouts that end in `Abort`, by the state that they watch.
  pure val TIMEOUTS = Map(
    4 -> ConnectTimeout, 5 -> AnswerTimeout, 6 -> IdleTimeout,
    7 -> ReleaseTimeout, 10 -> ReleaseTimeout, 11 -> ReleaseTimeout)

  /// Whether the event may happen now, and must do so in the end, if we can count on these
  /// reasons.
  def mustHappen(role: Role, event: Event, reasons: Set[Reason]): bool = {
    val state = sides.get(role).state
    def countOn(reason) = reasons.contains(reason)
    mayHappen(role, event) and match event {
      | Got(_) => countOn(Arrives)
      | TcpIsOpen => countOn(Arrives)
      | TcpComesIn => countOn(Arrives)
      | TcpClosed => countOn(if (network == Dead) DeadIsNoticed else Arrives)
      | Accept => countOn(ProgramAnswers)
      | Reject => countOn(ProgramAnswers)
      | AnswerRelease => countOn(ProgramAnswers)
      | TimerRanOut => countOn(Artim)
      | Abort => TIMEOUTS.keys().contains(state) and countOn(TIMEOUTS.get(state))
      | _ => false
    }
  }

  def isDone(role: Role): bool = Set(Unused, Closed).contains(sides.get(role).socket)
  val bothDone = ROLES.forall(isDone)

  def movesOn(role: Role, reasons: Set[Reason]): bool =
    EVENTS.exists(event => mustHappen(role, event, reasons))

  /// No side ever waits for the other one or the network alone. To see what a timeout is
  /// for, take it away:
  /// mise run model dimse --ask 'eachMovesOn(OWN.exclude(Set(ReleaseTimeout)))'
  def eachMovesOn(reasons: Set[Reason]): bool =
    ROLES.forall(role => isDone(role) or movesOn(role, reasons))

  invariant nobodyWaitsForever = eachMovesOn(OWN)

  /// The same over whole runs: both sides are done in the end, whatever the network does.
  /// `weakFair` says: as long as something that must happen can happen, something does.
  temporal everyConnectionEnds = {
    action somethingMust = {
      nondet role = ROLES.oneOf()
      nondet event = EVENTS.oneOf()
      all { mustHappen(role, event, OWN), happens(role, event) }
    }
    weakFair(somethingMust, vars) implies always(eventually(bothDone))
  }

  /// If nothing goes wrong, no timer is needed: both sides never wait for each other, except
  /// while the association is open.
  invariant calmRunNeedsNoTimer = troubles == Set() implies or {
    bothDone,
    ROLES.forall(role => sides.get(role).state == 6),
    ROLES.exists(role => movesOn(role, Set(Arrives, ProgramAnswers))),
  }

  // ---------------------------------------------------------------- One side by itself

  pure def socketFitsState(me: Side): bool = match me.socket {
    | Unused => me.state == 1 and me.program == NoAssociation
    | Dialing => me.state == 4
    | Connected => me.state != 1 and me.state != 4
    | Closed => me.state == 1
  }

  pure def timerFitsState(me: Side): bool = me.timer == Set(2, 13).contains(me.state)

  /// What the program knows is true, so it also hears how every association ended.
  pure def programFitsState(me: Side): bool = match me.program {
    | NoAssociation => Set(1, 2, 13).contains(me.state)
    | Opening => Set(3, 4, 5).contains(me.state)
    | InAssociation => Set(6, 7).contains(me.state)
    | AskedToRelease => Set(8, 9, 10, 11).contains(me.state)
    | WasReleased => Set(1, 12).contains(me.state)
    | _ => Set(1, 13).contains(me.state)
  }

  pure def isSound(me: Side): bool =
    socketFitsState(me) and timerFitsState(me) and programFitsState(me)

  /// The cells that only a bug in our driver could reach, DIMSE-CON-009, are never reached.
  def noDriverBug(role: Role): bool = EVENTS.forall(event =>
    mayHappen(role, event) implies actionFor(sides.get(role).state, event) != "driver bug")

  invariant eachSideIsSound = ROLES.forall(role => isSound(sides.get(role)) and noDriverBug(role))

  /// The same, whatever the other side does and however often, even if it is hostile: from
  /// any sound side, whatever could come leads to a sound side again.
  run anyPeerTest = {
    pure val anySide = tuples(
      1.to(13), Set(Unused, Dialing, Connected, Closed), Bool,
      Set(NoAssociation, Opening, InAssociation, AskedToRelease, WasRejected, WasReleased,
        Answered, WasAborted, WasBroken)
    ).map(((state, socket, timer, program)) => {
      state: state, socket: socket, timer: timer, program: program,
      sent: [], dataSent: 0, dataGot: 0,
    })
    assert(tuples(anySide.filter(isSound), ROLES, EVENTS).forall(((me, role, event)) =>
      couldCome(me, role, event) implies and {
        actionFor(me.state, event) != "driver bug",
        isSound(after(me, role, event)),
      }))
  }

  // ---------------------------------------------------------------- Both sides together

  def eachPair(holds: (Side, Side) => bool): bool =
    ROLES.forall(role => holds(sides.get(role), sides.get(otherThan(role))))

  val bothFollowTheTable = not(troubles.contains(WrongPduCame))

  /// Two sides that follow the table never send what the other one can't take.
  invariant noUnexpectedPdu = bothFollowTheTable implies
    ROLES.forall(role => PDUS.forall(pdu => mayHappen(role, Got(pdu)) implies
      not(Set("AA-1", "AA-7", "AA-8").contains(actionFor(sides.get(role).state, Got(pdu))))))

  /// Nobody goes to Sta13 in silence. Our last word is still on its way, or the other side
  /// got it, or is done by itself.
  invariant lastWordIsSent = network == Works implies eachPair((me, other) =>
    me.state == 13 and other.socket == Connected and not(Set(12, 13).contains(other.state))
      implies me.sent.select(pdu => Set(AssociateRj, ReleaseRp, AbortPdu).contains(pdu)) != [])

  /// "Broken" means that, and never hides an A-ABORT or an answer that we could have read.
  invariant brokenIsTrue = bothFollowTheTable implies ROLES.forall(role =>
    sides.get(role).program == WasBroken implies
      troubles.intersect(Set(CouldNotConnect, NetworkDied, ArtimRanOut, ProgramLeft)) != Set())

  /// "Released" can be trusted: the other side answered, and all data arrived, both ways.
  invariant releasedIsTrue = bothFollowTheTable implies eachPair((me, other) =>
    me.program == WasReleased and me.state == 1 implies and {
      other.program == Answered,
      me.dataGot == other.dataSent,
      other.dataGot == me.dataSent,
    })

  /// A side that answered a release has all data that the other side sent. It can't know
  /// whether the other side has all of its own.
  invariant answeredHasAllData = bothFollowTheTable implies eachPair((me, other) =>
    me.program == Answered implies me.dataGot == other.dataSent)

  /// The only ways to disagree about a release: the side that asked gave up before it read
  /// the answer, or the network died before the answer arrived.
  invariant releaseSplitsOnlyIf = bothFollowTheTable and bothDone implies eachPair((me, other) =>
    me.program == Answered implies or {
      other.program == WasReleased,
      other.program == WasAborted,
      other.program == WasBroken and network == Dead,
    })

  /// If nothing goes wrong, both sides agree and nothing is lost.
  invariant calmRunEndsWell = troubles == Set() and bothDone implies and {
    eachPair((me, other) => me.dataGot == other.dataSent),
    Set(
      (NoAssociation, NoAssociation),               // nobody opened a connection
      (WasRejected, WasRejected),
      (WasReleased, Answered), (Answered, WasReleased),
    ).contains((sides.get(Requester).program, sides.get(Acceptor).program)),
  }

  /// If nothing goes wrong, a side closes only after all PDUs were read, its own too. So
  /// nothing depends on what TCP does with unread ones. DIMSE-CON-012
  invariant calmCloseLosesNothing = troubles == Set() implies eachPair((me, other) =>
    me.socket == Closed implies me.sent == [] and other.sent == [])

  // ---------------------------------------------------------------- Example runs
  // Together they go through all 13 states. Every step is also checked to be possible.

  /// Both sides are in these states now.
  def areIn(requester: int, acceptor: int): bool =
    sides.get(Requester).state == requester and sides.get(Acceptor).state == acceptor

  run connects = init
    .then(happens(Requester, Open)).expect(areIn(4, 1))
    .then(happens(Requester, TcpIsOpen)).expect(areIn(5, 1))
    .then(happens(Acceptor, TcpComesIn)).expect(areIn(5, 2))
    .then(happens(Acceptor, Got(AssociateRq))).expect(areIn(5, 3))
    .then(happens(Acceptor, Accept)).expect(areIn(5, 6))
    .then(happens(Requester, Got(AssociateAc))).expect(areIn(6, 6))

  run oneImageTest = connects
    .then(happens(Requester, SendData))
    .then(happens(Requester, AskRelease)).expect(areIn(7, 6))
    .then(happens(Acceptor, Got(Data)))
    .then(happens(Acceptor, Got(ReleaseRq))).expect(areIn(7, 8))
    .then(happens(Acceptor, AnswerRelease)).expect(areIn(7, 13))
    .then(happens(Requester, Got(ReleaseRp))).expect(areIn(1, 13))
    .then(happens(Acceptor, TcpClosed)).expect(areIn(1, 1))

  run bothAskForTheReleaseTest = connects
    .then(happens(Requester, AskRelease)).expect(areIn(7, 6))
    .then(happens(Acceptor, AskRelease)).expect(areIn(7, 7))
    .then(happens(Requester, Got(ReleaseRq))).expect(areIn(9, 7))
    .then(happens(Acceptor, Got(ReleaseRq))).expect(areIn(9, 10))
    .then(happens(Requester, AnswerRelease)).expect(areIn(11, 10))
    .then(happens(Acceptor, Got(ReleaseRp))).expect(areIn(11, 12))
    .then(happens(Acceptor, AnswerRelease)).expect(areIn(11, 13))
    .then(happens(Requester, Got(ReleaseRp))).expect(areIn(1, 13))
    .then(happens(Acceptor, TcpClosed)).expect(areIn(1, 1))
}
