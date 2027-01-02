/// The state machine that `crates/dimse` is to have, for one side of a connection. It is
/// docs/dev/dimse/connection.md in Quint, and that page explains the states, events and
/// actions. `check.py` compares the two.
module state_machine {
  /// Who opened the connection, and who took it.
  type Role = Requester | Acceptor

  /// `OtherVersionRq` is an A-ASSOCIATE-RQ for a protocol version that we don't speak.
  type Pdu =
    | AssociateRq | OtherVersionRq | AssociateAc | AssociateRj | Data
    | ReleaseRq | ReleaseRp | AbortPdu | InvalidPdu

  type Event =
    | Open | TcpIsOpen | TcpComesIn | TcpClosed | TimerRanOut | Got(Pdu)
    | Accept | Reject | SendData | AskRelease | AnswerRelease | Abort

  /// What a program gets to hear.
  type News =
    | RequestCame | AcCame | DataCame | ReleaseAsked | Rejected | Released | Aborted | Broke

  /// The parts that the actions are made of.
  type Do =
    | Dial | TakeConnection | Close | StartTimer | StopTimer | Send(Pdu)
    | Tell(News)

  /// Every action of the spec: what to do, in order, and the next state.
  /// The name can't be ACTIONS: TLC, the checker, fails on that word.
  pure val ACTION_TABLE: str -> { do: List[Do], next: int } = Map(
    "AE-1"  -> { do: [Dial], next: 4 },
    "AE-2"  -> { do: [Send(AssociateRq)], next: 5 },
    "AE-3"  -> { do: [Tell(AcCame)], next: 6 },
    "AE-4"  -> { do: [Tell(Rejected), Close], next: 1 },
    "AE-5"  -> { do: [TakeConnection, StartTimer], next: 2 },
    "AE-6"  -> { do: [StopTimer, Tell(RequestCame)], next: 3 },
    "AE-7"  -> { do: [Send(AssociateAc)], next: 6 },
    "AE-8"  -> { do: [Send(AssociateRj), StartTimer], next: 13 },
    "DT-1"  -> { do: [Send(Data)], next: 6 },
    "DT-2"  -> { do: [Tell(DataCame)], next: 6 },
    "AR-1"  -> { do: [Send(ReleaseRq)], next: 7 },
    "AR-2"  -> { do: [Tell(ReleaseAsked)], next: 8 },
    "AR-3"  -> { do: [Tell(Released), Close], next: 1 },
    "AR-4"  -> { do: [Send(ReleaseRp), StartTimer], next: 13 },
    "AR-5"  -> { do: [StopTimer], next: 1 },
    "AR-6"  -> { do: [Tell(DataCame)], next: 7 },
    "AR-7"  -> { do: [Send(Data)], next: 8 },
    "AR-8"  -> { do: [Tell(ReleaseAsked)], next: 9 },
    "AR-9"  -> { do: [Send(ReleaseRp)], next: 11 },
    "AR-10" -> { do: [Tell(Released)], next: 12 },
    "AA-1"  -> { do: [Send(AbortPdu), StartTimer], next: 13 },
    "AA-2"  -> { do: [StopTimer, Close], next: 1 },
    "AA-3"  -> { do: [Tell(Aborted), Close], next: 1 },
    "AA-4"  -> { do: [Tell(Broke)], next: 1 },
    "AA-5"  -> { do: [StopTimer], next: 1 },
    "AA-6"  -> { do: [], next: 13 },
    "AA-7"  -> { do: [Send(AbortPdu)], next: 13 },
    "AA-8"  -> { do: [Send(AbortPdu), Tell(Aborted), StartTimer], next: 13 },

    // The two that depend on more than state and event.
    "AE-6, other version" -> { do: [StopTimer, Send(AssociateRj), StartTimer], next: 13 },
    "AR-8, as acceptor"   -> { do: [Tell(ReleaseAsked)], next: 10 },
  )

  /// The spec's table, in its order. "-" is an empty cell.
  pure val STATE_TABLE: Event -> List[str] = Map(
    // State            1       2       3       4       5       6       7       8       9       10      11      12      13
    Open             -> ["AE-1", "-",    "-",    "-",    "-",    "-",    "-",    "-",    "-",    "-",    "-",    "-",    "-"],
    TcpIsOpen        -> ["-",    "-",    "-",    "AE-2", "-",    "-",    "-",    "-",    "-",    "-",    "-",    "-",    "-"],
    Got(AssociateAc) -> ["-",    "AA-1", "AA-8", "-",    "AE-3", "AA-8", "AA-8", "AA-8", "AA-8", "AA-8", "AA-8", "AA-8", "AA-6"],
    Got(AssociateRj) -> ["-",    "AA-1", "AA-8", "-",    "AE-4", "AA-8", "AA-8", "AA-8", "AA-8", "AA-8", "AA-8", "AA-8", "AA-6"],
    TcpComesIn       -> ["AE-5", "-",    "-",    "-",    "-",    "-",    "-",    "-",    "-",    "-",    "-",    "-",    "-"],
    Got(AssociateRq) -> ["-",    "AE-6", "AA-8", "-",    "AA-8", "AA-8", "AA-8", "AA-8", "AA-8", "AA-8", "AA-8", "AA-8", "AA-7"],
    Accept           -> ["-",    "-",    "AE-7", "-",    "-",    "-",    "-",    "-",    "-",    "-",    "-",    "-",    "-"],
    Reject           -> ["-",    "-",    "AE-8", "-",    "-",    "-",    "-",    "-",    "-",    "-",    "-",    "-",    "-"],
    SendData         -> ["-",    "-",    "-",    "-",    "-",    "DT-1", "-",    "AR-7", "-",    "-",    "-",    "-",    "-"],
    Got(Data)        -> ["-",    "AA-1", "AA-8", "-",    "AA-8", "DT-2", "AR-6", "AA-8", "AA-8", "AA-8", "AA-8", "AA-8", "AA-6"],
    AskRelease       -> ["-",    "-",    "-",    "-",    "-",    "AR-1", "-",    "-",    "-",    "-",    "-",    "-",    "-"],
    Got(ReleaseRq)   -> ["-",    "AA-1", "AA-8", "-",    "AA-8", "AR-2", "AR-8", "AA-8", "AA-8", "AA-8", "AA-8", "AA-8", "AA-6"],
    Got(ReleaseRp)   -> ["-",    "AA-1", "AA-8", "-",    "AA-8", "AA-8", "AR-3", "AA-8", "AA-8", "AR-10","AR-3", "AA-8", "AA-6"],
    AnswerRelease    -> ["-",    "-",    "-",    "-",    "-",    "-",    "-",    "AR-4", "AR-9", "-",    "-",    "AR-4", "-"],
    Abort            -> ["-",    "-",    "AA-1", "AA-2", "AA-1", "AA-1", "AA-1", "AA-1", "AA-1", "AA-1", "AA-1", "AA-1", "-"],
    Got(AbortPdu)    -> ["-",    "AA-2", "AA-3", "-",    "AA-3", "AA-3", "AA-3", "AA-3", "AA-3", "AA-3", "AA-3", "AA-3", "AA-2"],
    TcpClosed        -> ["-",    "AA-5", "AA-4", "AA-4", "AA-4", "AA-4", "AA-4", "AA-4", "AA-4", "AA-4", "AA-4", "AA-4", "AR-5"],
    TimerRanOut      -> ["-",    "AA-2", "-",    "-",    "-",    "-",    "-",    "-",    "-",    "-",    "-",    "-",    "AA-2"],
    Got(InvalidPdu)  -> ["-",    "AA-1", "AA-8", "-",    "AA-8", "AA-8", "AA-8", "AA-8", "AA-8", "AA-8", "AA-8", "AA-8", "AA-7"],
  )

  pure val EVENTS = STATE_TABLE.keys().union(Set(Got(OtherVersionRq)))
  pure val FROM_PROGRAM = Set(Open, Accept, Reject, SendData, AskRelease, AnswerRelease)

  /// The name of the action for a state and an event. Empty cells follow our own rules.
  pure def actionFor(state: int, event: Event): str = {
    pure val row = if (event == Got(OtherVersionRq)) Got(AssociateRq) else event
    pure val cell = STATE_TABLE.get(row)[state - 1]
    if (cell != "-") cell
    else if (FROM_PROGRAM.contains(event)) "ignore"                       // DIMSE-CON-006
    else if (event == Abort) { if (state == 1) "ignore" else "AA-2" }     // DIMSE-CON-007
    else if (event == TimerRanOut) "ignore"                               // DIMSE-CON-008
    else if (event == TcpClosed and state == 1) "ignore"                  // DIMSE-CON-008
    else "driver bug"                                                     // DIMSE-CON-009
  }

  /// What `step` in crates/dimse is to return: what to do, and the next state.
  pure def react(state: int, role: Role, event: Event): { do: List[Do], next: int } = {
    pure val name = actionFor(state, event)
    if (name == "ignore" or name == "driver bug") { do: [], next: state }
    else if (name == "AE-6" and event == Got(OtherVersionRq)) ACTION_TABLE.get("AE-6, other version")
    else if (name == "AR-8" and role == Acceptor) ACTION_TABLE.get("AR-8, as acceptor")
    else ACTION_TABLE.get(name)
  }
}
