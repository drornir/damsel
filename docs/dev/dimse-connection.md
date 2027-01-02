---
last_updated: 2027-01-02
---

# DIMSE: connection

Who may send which [PDU](dimse-pdus.md) when, and how an association ends. Part of the
[DICOM network protocol](dimse.md), which explains the words.

It is one state machine for both roles, with 13 states, 19 events and 28 actions. In
Rust it is a function without any network in it:

```rust
fn step(state: State, role: Role, event: &Event) -> Result<(State, Vec<Action>), NotAllowed>
```

The driver turns what happens on the socket, the timer and in the program into events, and
carries out the actions in order. The standard calls the program the "service user",
and this machine the "service provider".

[`crates/dimse/model`](../../crates/dimse/model/connection.qnt) has the same machine in
Quint, twice, with a network in between. After a change on this page, change it there too
and run `mise run model`. See [Models](testing.md#models).

The usual way through it:

- **Requester**: 1, connect, 4, send the RQ, 5, get the AC, **6**, send the release, 7, get
  the answer, close, 1.
- **Acceptor**: 1, take the connection, 2, get the RQ, 3, send the AC, **6**, get the
  release, 8, answer it, 13, the other side closes, 1.

## States

PS3.8 9.2.1, tables 9-1 to 9-5.

| State | What it waits for                                                           | Who is in it                 |
| ----- | --------------------------------------------------------------------------- | ---------------------------- |
| Sta1  | nothing: there is no connection                                             | both                         |
| Sta2  | the A-ASSOCIATE-RQ, on a connection that just opened                        | acceptor                     |
| Sta3  | our program to accept or reject                                             | acceptor                     |
| Sta4  | the TCP connection to open                                                  | requester                    |
| Sta5  | the A-ASSOCIATE-AC or A-ASSOCIATE-RJ                                        | requester                    |
| Sta6  | anything: the association is open                                           | both                         |
| Sta7  | the A-RELEASE-RP, after we asked for the release                            | both                         |
| Sta8  | our program to answer the release that the other side asked for             | both                         |
| Sta9  | our program to answer, after both asked at once                             | requester of the association |
| Sta10 | the A-RELEASE-RP, after both asked at once                                  | acceptor of the association  |
| Sta11 | the A-RELEASE-RP, after both asked at once and we answered                  | requester of the association |
| Sta12 | our program to answer, after both asked at once and the other side answered | acceptor of the association  |
| Sta13 | the other side to close the TCP connection. The association is over         | both                         |

## Events

The standard doesn't number them. The numbers here follow the order of its table.

| Event | What happened                                                      | From    |
| ----- | ------------------------------------------------------------------ | ------- |
| 1     | Our program wants to open an association                           | program |
| 2     | The TCP connection that we opened is there                         | network |
| 3     | An A-ASSOCIATE-AC came                                             | PDU     |
| 4     | An A-ASSOCIATE-RJ came                                             | PDU     |
| 5     | Someone opened a TCP connection to us                              | network |
| 6     | An A-ASSOCIATE-RQ came                                             | PDU     |
| 7     | Our program accepts the association                                | program |
| 8     | Our program rejects the association                                | program |
| 9     | Our program wants to send data                                     | program |
| 10    | A P-DATA-TF came                                                   | PDU     |
| 11    | Our program wants to release the association                       | program |
| 12    | An A-RELEASE-RQ came                                               | PDU     |
| 13    | An A-RELEASE-RP came                                               | PDU     |
| 14    | Our program answers the release                                    | program |
| 15    | Our program wants to abort                                         | program |
| 16    | An A-ABORT came                                                    | PDU     |
| 17    | The TCP connection is closed or broken, or could not be opened     | network |
| 18    | The ARTIM timer ran out                                            | timer   |
| 19    | An unknown or [invalid](dimse-pdus.md#rules-for-all-pdus) PDU came | PDU     |

ARTIM is the Association Request/Reject/Release Timer. It runs only while we wait for an
A-ASSOCIATE-RQ or for the other side to close the connection.

## Actions

PS3.8 9.2.2, tables 9-6 to 9-9. "Tell" means: pass it on to our program.

| Action | What to do, in this order | Next state |
| --- | --- | --- |
| AE-1 | Open a TCP connection | Sta4 |
| AE-2 | Send the A-ASSOCIATE-RQ | Sta5 |
| AE-3 | Tell: accepted | Sta6 |
| AE-4 | Tell: rejected. Close the connection | Sta1 |
| AE-5 | Accept the TCP connection. Start the timer | Sta2 |
| AE-6 | Stop the timer. If this code can handle the request, tell: a request came. If not, send an A-ASSOCIATE-RJ and start the timer | Sta3, or Sta13 if not |
| AE-7 | Send the A-ASSOCIATE-AC | Sta6 |
| AE-8 | Send the A-ASSOCIATE-RJ. Start the timer | Sta13 |
| DT-1 | Send the P-DATA-TF | Sta6 |
| DT-2 | Tell: data came | Sta6 |
| AR-1 | Send an A-RELEASE-RQ | Sta7 |
| AR-2 | Tell: the other side asks for a release | Sta8 |
| AR-3 | Tell: released. Close the connection | Sta1 |
| AR-4 | Send an A-RELEASE-RP. Start the timer | Sta13 |
| AR-5 | Stop the timer | Sta1 |
| AR-6 | Tell: data came | Sta7 |
| AR-7 | Send the P-DATA-TF | Sta8 |
| AR-8 | Tell: the other side asks for a release too | Sta9 if we requested the association, else Sta10 |
| AR-9 | Send an A-RELEASE-RP | Sta11 |
| AR-10 | Tell: released | Sta12 |
| AA-1 | Send an A-ABORT with source 0. Start the timer, or start it again if it runs | Sta13 |
| AA-2 | Stop the timer if it runs. Close the connection | Sta1 |
| AA-3 | Tell: aborted, and by whom, which is the source in the A-ABORT. Close the connection | Sta1 |
| AA-4 | Tell: the connection broke | Sta1 |
| AA-5 | Stop the timer | Sta1 |
| AA-6 | Ignore the PDU | Sta13 |
| AA-7 | Send an A-ABORT | Sta13 |
| AA-8 | Send an A-ABORT with source 2. Tell: aborted by our side. Start the timer | Sta13 |

## The table

PS3.8 9.2.3, table 9-10. Each cell is an action and the number of the next state. An empty
cell is covered [below](#empty-cells).

| Event                  | Sta1   | Sta2         | Sta3    | Sta4   | Sta5    | Sta6    | Sta7         | Sta8    | Sta9    | Sta10    | Sta11   | Sta12   | Sta13   |
| ---------------------- | ------ | ------------ | ------- | ------ | ------- | ------- | ------------ | ------- | ------- | -------- | ------- | ------- | ------- |
| **1** Open             | AE-1 4 |              |         |        |         |         |              |         |         |          |         |         |         |
| **2** TCP is open      |        |              |         | AE-2 5 |         |         |              |         |         |          |         |         |         |
| **3** AC               |        | AA-1 13      | AA-8 13 |        | AE-3 6  | AA-8 13 | AA-8 13      | AA-8 13 | AA-8 13 | AA-8 13  | AA-8 13 | AA-8 13 | AA-6 13 |
| **4** RJ               |        | AA-1 13      | AA-8 13 |        | AE-4 1  | AA-8 13 | AA-8 13      | AA-8 13 | AA-8 13 | AA-8 13  | AA-8 13 | AA-8 13 | AA-6 13 |
| **5** TCP comes in     | AE-5 2 |              |         |        |         |         |              |         |         |          |         |         |         |
| **6** RQ               |        | AE-6 3 or 13 | AA-8 13 |        | AA-8 13 | AA-8 13 | AA-8 13      | AA-8 13 | AA-8 13 | AA-8 13  | AA-8 13 | AA-8 13 | AA-7 13 |
| **7** Accept           |        |              | AE-7 6  |        |         |         |              |         |         |          |         |         |         |
| **8** Reject           |        |              | AE-8 13 |        |         |         |              |         |         |          |         |         |         |
| **9** Send data        |        |              |         |        |         | DT-1 6  |              | AR-7 8  |         |          |         |         |         |
| **10** P-DATA-TF       |        | AA-1 13      | AA-8 13 |        | AA-8 13 | DT-2 6  | AR-6 7       | AA-8 13 | AA-8 13 | AA-8 13  | AA-8 13 | AA-8 13 | AA-6 13 |
| **11** Ask for release |        |              |         |        |         | AR-1 7  |              |         |         |          |         |         |         |
| **12** RELEASE-RQ      |        | AA-1 13      | AA-8 13 |        | AA-8 13 | AR-2 8  | AR-8 9 or 10 | AA-8 13 | AA-8 13 | AA-8 13  | AA-8 13 | AA-8 13 | AA-6 13 |
| **13** RELEASE-RP      |        | AA-1 13      | AA-8 13 |        | AA-8 13 | AA-8 13 | AR-3 1       | AA-8 13 | AA-8 13 | AR-10 12 | AR-3 1  | AA-8 13 | AA-6 13 |
| **14** Answer release  |        |              |         |        |         |         |              | AR-4 13 | AR-9 11 |          |         | AR-4 13 |         |
| **15** Abort           |        |              | AA-1 13 | AA-2 1 | AA-1 13 | AA-1 13 | AA-1 13      | AA-1 13 | AA-1 13 | AA-1 13  | AA-1 13 | AA-1 13 |         |
| **16** A-ABORT         |        | AA-2 1       | AA-3 1  |        | AA-3 1  | AA-3 1  | AA-3 1       | AA-3 1  | AA-3 1  | AA-3 1   | AA-3 1  | AA-3 1  | AA-2 1  |
| **17** TCP closed      |        | AA-5 1       | AA-4 1  | AA-4 1 | AA-4 1  | AA-4 1  | AA-4 1       | AA-4 1  | AA-4 1  | AA-4 1   | AA-4 1  | AA-4 1  | AR-5 1  |
| **18** Timer           |        | AA-2 1       |         |        |         |         |              |         |         |          |         |         | AA-2 1  |
| **19** Invalid PDU     |        | AA-1 13      | AA-8 13 |        | AA-8 13 | AA-8 13 | AA-8 13      | AA-8 13 | AA-8 13 | AA-8 13  | AA-8 13 | AA-8 13 | AA-7 13 |

| ID | Requirement | From |
| --- | --- | --- |
| DIMSE-CON-001 | Every cell of the table that is not empty must be followed, in both roles. | PS3.8 9.2.3 |
| DIMSE-CON-002 | The state machine must be a function of state, role and event, without network, clock or memory of its own. | Damsel, proposed |
| DIMSE-CON-003 | The actions of a cell must be carried out in the order given above, and before the next event is handled. | Damsel, proposed |
| DIMSE-CON-004 | Each TCP connection must carry exactly one association. Another one needs a new connection. | PS3.8 9.1.1 |
| DIMSE-CON-005 | In AE-6, the state machine itself must reject only a wrong protocol version. AE titles and everything else are up to the program, in Sta3. | PS3.8 9.2.2, Damsel, proposed |

### Empty cells

The standard leaves 124 of the 247 cells empty, and doesn't say what that means. None
may crash us.

| ID | Requirement | From |
| --- | --- | --- |
| DIMSE-CON-006 | If the program asks for something that its state doesn't allow (events 1, 7, 8, 9, 11 and 14), it must get an error, and neither the state nor the connection may change. That does happen: the other side can abort just before we send. | Damsel, proposed |
| DIMSE-CON-007 | If the program aborts in Sta2 or Sta13, such as when Damsel stops, the connection must be closed as with AA-2. In Sta1 nothing must happen. | Damsel, proposed |
| DIMSE-CON-008 | A timer that runs out in a state that doesn't use it, and a close in Sta1, must be ignored: they came too late. | Damsel, proposed |
| DIMSE-CON-009 | All other empty cells, such as a PDU without a connection, must return an error to the driver, because it has a bug. | Damsel, proposed |
| DIMSE-CON-029 | Once our end is closed, the driver must hand in nothing more from that connection: no PDU that it has already read, and no connection that opens after the program gave up in Sta4. On event 17 the driver must close our end too. | Damsel, proposed |

## The timer

| ID | Requirement | From |
| --- | --- | --- |
| DIMSE-CON-010 | The time of the ARTIM timer must be a setting. The default is in [the limits](dimse-choices.md#limits). | PS3.8 9.1.5 |
| DIMSE-CON-011 | The ARTIM timer must not be used for other waits, such as for an A-ASSOCIATE-AC or an A-RELEASE-RP. Those get [timeouts](dimse-choices.md#timeouts) of their own, which end in event 15. | PS3.8 9.2.2, 9.1.4 |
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
| DIMSE-CON-016 | If a release comes while a request is still open, Damsel must stop working on it, except for a C-STORE whose image has come completely: that is answered first. | Damsel, proposed |
| DIMSE-CON-017 | If a release comes in the middle of a message, Damsel must abort instead of answering. | Damsel, proposed |

## Aborts and broken connections

| ID | Requirement | From |
| --- | --- | --- |
| DIMSE-CON-018 | An A-ABORT that our program asks for must have source 0 and reason 0. One that the state machine sends by itself must have source 2, and a [reason](dimse-pdus.md#a-abort-0x07). | PS3.8 9.2.2, 9.3.8 |
| DIMSE-CON-019 | In Sta2 the table says AA-1, so even an invalid PDU must be answered with source 0 and reason 0. The real reason goes into our log. | PS3.8 9.2.3 |
| DIMSE-CON-020 | For AA-7 the standard gives no source. Damsel must send source 2. | Damsel, proposed |
| DIMSE-CON-021 | In Sta13, Damsel must keep reading and throw away what comes. If it closed with unread bytes, TCP would reset the connection, and the other side might never see our last PDU. | Damsel, proposed |
| DIMSE-CON-022 | Closing must not wait, and must still deliver what was sent before. That is the default of sockets. Never set `SO_LINGER` to 0, which throws it away. | PS3.8 9.1.4, Damsel, proposed |
| DIMSE-CON-023 | Damsel must not just close an open association. It releases or aborts. | PS3.8 9.1.4, Damsel, proposed |
| DIMSE-CON-024 | TCP keepalive should be on, so that a side that vanished without closing is noticed. | Damsel, proposed |
| DIMSE-CON-025 | A message that is incomplete when the connection ends must be thrown away. | Damsel, proposed |
| DIMSE-CON-026 | An error or panic inside Damsel must end only the connection it happened on, with an A-ABORT of source 2 and reason 0. | Damsel, decided |

## Ports

| ID            | Requirement                                                                                                | From                          |
| ------------- | ---------------------------------------------------------------------------------------------------------- | ----------------------------- |
| DIMSE-CON-027 | The port that Damsel listens on, and those of the systems it connects to, must be settings.                | PS3.8 9.1.1                   |
| DIMSE-CON-028 | The default port should be 11112. The standard prefers 104, but that needs special rights on many systems. | PS3.8 9.1.1, Damsel, proposed |
