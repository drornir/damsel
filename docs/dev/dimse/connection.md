---
last_updated: 2027-01-02
---

# DIMSE: connection

Who may send which [PDU](pdus.md) when, and how an association ends. Part of the
[DICOM network protocol](index.md), which explains the words.

It is one state machine for both roles, with 13 states, 19 events and 28 actions. In
Rust it is a function without any network in it:

```rust
fn step(state: State, role: Role, event: &Event) -> Result<(State, Vec<Action>), NotAllowed>
```

The driver turns what happens on the socket, the timer and in the program into events, and
carries out the actions in order. The standard calls the program the "service user",
and this machine the "service provider".

**[state_machine.qnt](../../../tests/tla/dimse/state_machine.qnt) is the specification**:
the states, the events, the actions and the table. It is written in
[Quint](../testing.md#models), so that a checker can try every order of events with two such
machines and a network in between. Run `mise run model` after changing it.

This page has what the file can't say.

The usual way through it:

- **Requester**: 1, connect, 4, send the RQ, 5, get the AC, **6**, send the release, 7, get
  the answer, close, 1.
- **Acceptor**: 1, take the connection, 2, get the RQ, 3, send the AC, **6**, get the
  release, 8, answer it, 13, the other side closes, 1.

## The state machine

| ID | Requirement | From |
| --- | --- | --- |
| DIMSE-CON-001 | Every cell of `STATE_TABLE` that is not empty must be followed, in both roles. | PS3.8 9.2.3 |
| DIMSE-CON-002 | The state machine must be a function of state, role and event, without network, clock or memory of its own. | Damsel, proposed |
| DIMSE-CON-003 | The actions of a cell must be carried out in the order that `ACTION_TABLE` gives, and before the next event is handled. | Damsel, proposed |
| DIMSE-CON-004 | Each TCP connection must carry exactly one association. Another one needs a new connection. | PS3.8 9.1.1 |
| DIMSE-CON-005 | In AE-6, the state machine itself must reject only a wrong protocol version. AE titles and everything else are up to the program, in Sta3. | PS3.8 9.2.2, Damsel, proposed |

### Empty cells

The standard leaves 124 of the 247 cells empty, and doesn't say what that means. None
may crash us.

| ID | Requirement | From |
| --- | --- | --- |
| DIMSE-CON-006 | If the program asks for something that its state doesn't allow (`FROM_PROGRAM` in the file), it must get an error, and neither the state nor the connection may change. That does happen: the other side can abort just before we send. | Damsel, proposed |
| DIMSE-CON-007 | If the program aborts in Sta2 or Sta13, such as when Damsel stops, the connection must be closed as with AA-2. In Sta1 nothing must happen. | Damsel, proposed |
| DIMSE-CON-008 | A timer that runs out in a state that doesn't use it, and a close in Sta1, must be ignored: they came too late. | Damsel, proposed |
| DIMSE-CON-009 | All other empty cells, such as a PDU without a connection, must return an error to the driver, because it has a bug. | Damsel, proposed |
| DIMSE-CON-029 | Once our end is closed, the driver must hand in nothing more from that connection: no PDU that it has already read, and no connection that opens after the program gave up in Sta4. On `TcpClosed` the driver must close our end too. | Damsel, proposed |

## The timer

ARTIM is the Association Request/Reject/Release Timer. It runs only while we wait for an
A-ASSOCIATE-RQ or for the other side to close the connection.

| ID | Requirement | From |
| --- | --- | --- |
| DIMSE-CON-010 | The time of the ARTIM timer must be a setting. The default is in [the limits](choices.md#limits). | PS3.8 9.1.5 |
| DIMSE-CON-011 | The ARTIM timer must not be used for other waits, such as for an A-ASSOCIATE-AC or an A-RELEASE-RP. Those get [timeouts](choices.md#timeouts) of their own, which end in `Abort`. | PS3.8 9.2.2, 9.1.4 |
| DIMSE-CON-030 | Sending must not wait until the other side reads. The driver puts the PDU in a queue, and goes on with the next action and event. Otherwise a side that doesn't read keeps the timer of AA-1 from starting, and nothing ends the connection. Only the program waits, before it sends more data. | Damsel, proposed |

## Release

Who asks for the release closes the connection, once the answer is there. The other side
answers and waits for that in Sta13, and closes only if the timer runs out.

If both ask at once, the **requester of the association** answers first (Sta9), then the
acceptor (Sta12). Then the requester closes:

```mermaid
sequenceDiagram
    participant R as Requester
    participant A as Acceptor
    Note over R,A: both in Sta6
    R->>A: A-RELEASE-RQ
    A->>R: A-RELEASE-RQ
    Note over R: Sta7, then Sta9
    Note over A: Sta7, then Sta10
    R->>A: A-RELEASE-RP
    Note over R: Sta11
    Note over A: Sta12
    A->>R: A-RELEASE-RP
    Note over A: Sta13
    R->>A: TCP close
    Note over R,A: both in Sta1
```

The acceptor hears "released" in Sta12 already (AR-10), but it isn't over: until it has
answered, it can still hear of an abort or a broken connection.

**Only the side that gets the last answer knows how it went.** It knows that both sides have
all data. The side that answered last has all data too, but isn't told whether its answer
arrived, nor the last data that it sent before. If the other side gave up or the network
broke just then, one side saw a clean release and the other didn't.

| ID | Requirement | From |
| --- | --- | --- |
| DIMSE-CON-012 | After we answered a release, we must not close the connection before the other side does or the timer runs out. Docker Desktop on macOS drops some of the next connections if we do. | PS3.8 9.2.2 |
| DIMSE-CON-013 | After we asked for a release, we must still take data, until the answer comes. | PS3.8 9.2.3, 7.2.2 |
| DIMSE-CON-014 | After we asked for a release, we must not send data. | PS3.8 7.2.2 |
| DIMSE-CON-015 | A release must be answered or end in an abort. It can't be turned down. | PS3.8 7.2.2 |
| DIMSE-CON-016 | If a release comes while a request is still open, Damsel must stop working on the request and answer the release. Two exceptions: a C-STORE whose image has come completely is answered first, and a C-MOVE [goes on](messages.md#sending-the-images) without its requester. | Damsel, proposed, for C-MOVE decided |
| DIMSE-CON-017 | If a release comes in the middle of a message, Damsel must abort instead of answering. | Damsel, proposed |

## Aborts and broken connections

| ID | Requirement | From |
| --- | --- | --- |
| DIMSE-CON-018 | An A-ABORT that our program asks for must have source 0 and reason 0. One that the state machine sends by itself must have source 2, and a [reason](pdus.md#a-abort-0x07). | PS3.8 9.2.2, 9.3.8 |
| DIMSE-CON-019 | In Sta2 the table says AA-1, so even an invalid PDU must be answered with source 0 and reason 0. The real reason goes into our log. | PS3.8 9.2.3 |
| DIMSE-CON-020 | For AA-7 the standard gives no source. Damsel must send source 2. | Damsel, proposed |
| DIMSE-CON-021 | In Sta13, Damsel must keep reading and throw away what comes. If it closed with unread bytes, TCP would reset the connection, and the other side might never see our last PDU. | Damsel, proposed |
| DIMSE-CON-022 | Closing must not wait, and must still deliver what was sent before. That is the default of sockets. Never set `SO_LINGER` to 0, which throws it away. | PS3.8 9.1.4, Damsel, proposed |
| DIMSE-CON-023 | Damsel must not just close an open association. It releases or aborts. | PS3.8 9.1.4, Damsel, proposed |
| DIMSE-CON-024 | TCP keepalive must be on, so that a side that vanished without closing is noticed. Its [times](choices.md#timeouts) are settings. | Damsel, proposed |
| DIMSE-CON-025 | A message that is incomplete when the connection ends must be thrown away. | Damsel, proposed |
| DIMSE-CON-026 | An error or panic inside Damsel must end only the connection it happened on, with an A-ABORT of source 2 and reason 0. | Damsel, decided |

## Ports

| ID            | Requirement                                                                                                | From                          |
| ------------- | ---------------------------------------------------------------------------------------------------------- | ----------------------------- |
| DIMSE-CON-027 | The port that Damsel listens on, and those of the systems it connects to, must be settings.                | PS3.8 9.1.1                   |
| DIMSE-CON-028 | The default port should be 11112. The standard prefers 104, but that needs special rights on many systems. | PS3.8 9.1.1, Damsel, proposed |
