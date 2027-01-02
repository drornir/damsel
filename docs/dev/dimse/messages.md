---
last_updated: 2027-01-02
---

# DIMSE: messages

What goes over an open association: C-ECHO, C-STORE, C-FIND, C-MOVE and C-CANCEL. Part
of the [DICOM network protocol](index.md), which explains the words.

A message is a command set, which may be followed by a dataset. Both go out cut into
[PDVs](pdus.md#cutting-messages-into-pieces). A request gets one answer, or several
if it takes time: then all but the last have a status that says "pending".

## The command set

A list of elements, each of them:

| Offset | Size   | Field   | Value                                         |
| ------ | ------ | ------- | --------------------------------------------- |
| 0      | 2      | Group   | `0x0000`                                      |
| 2      | 2      | Element | see below                                     |
| 4      | 4      | Length  | the number of bytes in the value, always even |
| 8      | Length | Value   |                                               |

All numbers are little endian. This is Implicit VR Little Endian: the type of a value (the
VR) isn't in the bytes, but follows from the element.

| ID | Requirement | From |
| --- | --- | --- |
| DIMSE-MSG-001 | Command sets must be encoded as above, whatever transfer syntax the context has. | PS3.7 6.3.1 |
| DIMSE-MSG-002 | Elements must be sent in increasing order, each at most once. | PS3.7 6.3.1 |
| DIMSE-MSG-003 | Elements in another order should be accepted. | Damsel, proposed |
| DIMSE-MSG-004 | Values must have an even length. UIDs get a NUL at the end if needed, text and AE titles a space. Both must be dropped when reading. | PS3.7 6.3.1, PS3.5 6.2, 9.1 |
| DIMSE-MSG-005 | Group Length must be sent first, and count the bytes after itself. | PS3.7 9.3, E.1 |
| DIMSE-MSG-006 | The received Group Length must not be relied on. The control header of the last PDV says where the command ends. | PS3.7 6.3.1, Damsel, proposed |
| DIMSE-MSG-007 | Unknown elements must be skipped. | Damsel, proposed |
| DIMSE-MSG-008 | Damsel must abort, with source 0, if a command set can't be read: an element runs past the end, has the wrong size for a number, or is missing and needed to answer. Those are Command Field, Message ID and, for an operation that Damsel doesn't have, Command Data Set Type. | Damsel, proposed |
| DIMSE-MSG-078 | If an element comes twice in a command set with the same value, it must count once. | Damsel, decided |
| DIMSE-MSG-079 | If an element comes twice in a command set with different values, Damsel must abort with source 0, for the same reason as in DIMSE-PDU-040. | Damsel, proposed |
| DIMSE-MSG-009 | If another required element is missing in a request, Damsel must go on with the value that it has to have. The SOP class is that of the presentation context, the instance UID of a C-STORE is in its dataset, the priority is medium, and whether a dataset follows depends on the operation. If the value can't be known, like a Move Destination, the answer must be C000. | Damsel, proposed |

### Elements

**Yes** means that it must be there, and *may* that it can be. An empty cell means that it
isn't part of the message.

| ID | Requirement | From |
| --- | --- | --- |
| DIMSE-MSG-081 | Messages must have the elements that these tables say, and no others. | PS3.7 9.3, E.1 |

| Element | Name                               | VR  | STORE RQ | STORE RSP | FIND RQ | FIND RSP | MOVE RQ | MOVE RSP | ECHO RQ | ECHO RSP | CANCEL RQ |
| ------- | ---------------------------------- | --- | -------- | --------- | ------- | -------- | ------- | -------- | ------- | -------- | --------- |
| 0000    | Group Length                       | UL  | yes      | yes       | yes     | yes      | yes     | yes      | yes     | yes      | yes       |
| 0002    | Affected SOP Class UID             | UI  | yes      | may       | yes     | may      | yes     | may      | yes     | may      |           |
| 0100    | Command Field                      | US  | yes      | yes       | yes     | yes      | yes     | yes      | yes     | yes      | yes       |
| 0110    | Message ID                         | US  | yes      |           | yes     |          | yes     |          | yes     |          |           |
| 0120    | Message ID Being Responded To      | US  |          | yes       |         | yes      |         | yes      |         | yes      | yes       |
| 0600    | Move Destination                   | AE  |          |           |         |          | yes     |          |         |          |           |
| 0700    | Priority                           | US  | yes      |           | yes     |          | yes     |          |         |          |           |
| 0800    | Command Data Set Type              | US  | yes      | yes       | yes     | yes      | yes     | yes      | yes     | yes      | yes       |
| 0900    | Status                             | US  |          | yes       |         | yes      |         | yes      |         | yes      |           |
| 1000    | Affected SOP Instance UID          | UI  | yes      | may       |         |          |         |          |         |          |           |
| 1020    | Number of Remaining Sub-operations | US  |          |           |         |          |         | may      |         |          |           |
| 1021    | Number of Completed Sub-operations | US  |          |           |         |          |         | may      |         |          |           |
| 1022    | Number of Failed Sub-operations    | US  |          |           |         |          |         | may      |         |          |           |
| 1023    | Number of Warning Sub-operations   | US  |          |           |         |          |         | may      |         |          |           |
| 1030    | Move Originator AE Title           | AE  | may      |           |         |          |         |          |         |          |           |
| 1031    | Move Originator Message ID         | US  | may      |           |         |          |         |          |         |          |           |

UL is a 4-byte number, and US a 2-byte one. UI is a UID, and AE an AE title. When the
counts are needed is in [C-MOVE](#c-move).

Any answer with a warning or failure may also have:

| Element | Name              | VR  | Value                                                                           |
| ------- | ----------------- | --- | ------------------------------------------------------------------------------- |
| 0901    | Offending Element | AT  | tags of the elements that caused it. Each is two 2-byte numbers: group, element |
| 0902    | Error Comment     | LO  | text, up to 64 characters                                                       |

### Values

| Command Field  | Request  | Answer   |
| -------------- | -------- | -------- |
| C-STORE        | `0x0001` | `0x8001` |
| C-GET          | `0x0010` | `0x8010` |
| C-FIND         | `0x0020` | `0x8020` |
| C-MOVE         | `0x0021` | `0x8021` |
| C-ECHO         | `0x0030` | `0x8030` |
| N-EVENT-REPORT | `0x0100` | `0x8100` |
| N-GET          | `0x0110` | `0x8110` |
| N-SET          | `0x0120` | `0x8120` |
| N-ACTION       | `0x0130` | `0x8130` |
| N-CREATE       | `0x0140` | `0x8140` |
| N-DELETE       | `0x0150` | `0x8150` |
| C-CANCEL       | `0x0FFF` | none     |

| Element               | Values                                                  |
| --------------------- | ------------------------------------------------------- |
| Priority              | `0x0000` medium, `0x0001` high, `0x0002` low            |
| Command Data Set Type | `0x0101` no dataset follows. Anything else: one follows |

| ID | Requirement | From |
| --- | --- | --- |
| DIMSE-MSG-010 | A dataset must follow exactly if Command Data Set Type isn't `0x0101`. | PS3.7 9.3, E.1 |
| DIMSE-MSG-011 | If one follows, Damsel must send `0x0001`, like DCMTK. | Damsel, proposed |
| DIMSE-MSG-012 | If a C-STORE, C-FIND or C-MOVE request says that no dataset follows, the answer must be C000. If a C-ECHO or C-CANCEL says that one does, Damsel must read it and throw it away, up to the [limit](choices.md#limits). | Damsel, proposed |
| DIMSE-MSG-013 | An Error Comment must be at most 64 ASCII characters. It should say what is wrong in words that help whoever reads the sender's log, and must not hold patient data. | PS3.7 C, E.1, Damsel, proposed |

## Requests and answers

| ID | Requirement | From |
| --- | --- | --- |
| DIMSE-MSG-014 | Each request except C-CANCEL must get exactly one final answer, unless the association ends first. | PS3.7 9.2.1 |
| DIMSE-MSG-015 | An answer must name the Message ID of its request, and use the same presentation context. | PS3.7 9.3, Damsel, proposed |
| DIMSE-MSG-016 | Damsel must copy the SOP class and instance UID of the request into its answers, though they are optional. It must not require them in the answers that it gets. | Damsel, proposed |
| DIMSE-MSG-017 | A Message ID must not be used again on an association while its request is open. | PS3.7 9.1 |
| DIMSE-MSG-018 | As requester, Damsel must wait for the final answer before sending the next request. Only C-CANCEL may come in between. | PS3.7 7.3, D.3.3.3 |
| DIMSE-MSG-019 | If another request comes while one is open, Damsel must finish the first and then take the next. The other side broke the rule, but refusing would lose images. | Damsel, proposed |
| DIMSE-MSG-020 | If that other request has the Message ID of the open one, its answer must be 0210. | PS3.7 C, Damsel, proposed |
| DIMSE-MSG-021 | Damsel must keep reading while it writes. Otherwise it misses an abort, a C-CANCEL or an early answer, and two sides that both only write hang forever. What it reads ahead has a [limit](choices.md#limits). | Damsel, proposed |
| DIMSE-MSG-022 | Damsel must read a request's dataset to the end before the final answer, even if it is clear early on that it will fail. The standard allows a failure to come earlier, but not every sender expects that. The only exception is a dataset over its limit, DIMSE-LIM-028. | Damsel, proposed |
| DIMSE-MSG-023 | As requester, Damsel must accept a failure that comes while it is still sending the dataset. It must still send the rest, or end the message with a last piece. | PS3.7 9.3.1.3 |
| DIMSE-MSG-024 | A request with an operation that Damsel doesn't have must be answered with 0211, after reading its dataset as in DIMSE-MSG-012. The answer's Command Field is that of the request plus `0x8000`. | PS3.7 C, Damsel, proposed |
| DIMSE-MSG-025 | If the SOP class in the command isn't that of the presentation context, or doesn't fit the operation, the answer must be 0122. | PS3.7 C, Damsel, proposed |
| DIMSE-MSG-026 | An answer to a request that isn't open must end in an abort, with source 0. | Damsel, proposed |
| DIMSE-MSG-027 | Damsel must accept every priority, and may ignore it. | PS3.4 C.4.1.1, C.4.2.1, Damsel, proposed |

## Statuses

A 2-byte number. The first digits tell the class, and there are no others.

| Status                                          | Class   | More answers follow? |
| ----------------------------------------------- | ------- | -------------------- |
| 0000                                            | success | no                   |
| FF00, FF01                                      | pending | **yes**              |
| FE00                                            | cancel  | no                   |
| 0001, Bxxx, 0107, 0116                          | warning | no                   |
| Axxx, Cxxx, 01xx and 02xx, except the two above | failure | no                   |

| ID            | Requirement                                                                             | From             |
| ------------- | --------------------------------------------------------------------------------------- | ---------------- |
| DIMSE-MSG-028 | Damsel must decide by class what a received status means, and keep the number for logs. | PS3.7 C          |
| DIMSE-MSG-029 | A status that is in no class must be treated as a failure.                              | Damsel, proposed |
| DIMSE-MSG-030 | Damsel must only send the statuses in the table below.                                  | Damsel, proposed |

What Damsel sends. Which statuses an operation has comes from the standard: PS3.7 C for
those that begin with 01 or 02, and PS3.4 tables B.2-1, C.4-1 and C.4-2 for the others.
When we send them is proposed.

| Status | Operations              | Damsel sends it when                                                                        |
| ------ | ----------------------- | ------------------------------------------------------------------------------------------- |
| 0000   | all                     | it worked. For C-STORE see DIMSE-MSG-032                                                    |
| 0122   | all                     | the SOP class is the wrong one                                                              |
| 0210   | all                     | the Message ID is already in use                                                            |
| 0211   | unknown ones            | Damsel doesn't have this operation                                                          |
| 0124   | all but C-ECHO          | this system may not do this                                                                 |
| A700   | C-STORE, C-FIND         | there is no space, or the storage or database can't be reached. Trying again later can help |
| A701   | C-MOVE                  | the same, while looking for the images                                                      |
| A702   | C-MOVE                  | the destination can't be reached, or takes none of the images                               |
| A801   | C-MOVE                  | the destination is unknown                                                                  |
| A900   | C-STORE                 | dataset and command don't name the same image                                               |
| A900   | C-FIND, C-MOVE          | the identifier doesn't fit: no level, an unknown one, a missing key, or DIMSE-MSG-064       |
| C000   | C-STORE, C-FIND, C-MOVE | the dataset or command can't be read, or anything else went wrong                           |
| C001   | C-STORE                 | another image is already stored under this UID                                              |
| FF00   | C-FIND, C-MOVE          | more follows                                                                                |
| FF01   | C-FIND                  | more follows, and some optional keys of the search aren't supported                         |
| FE00   | C-FIND, C-MOVE          | it was cancelled                                                                            |
| B000   | C-MOVE                  | some images failed or got a warning                                                         |

Other systems also send these warnings for a C-STORE. The image is stored all the same:

| Status | Meaning                                 |
| ------ | --------------------------------------- |
| B000   | some elements were changed              |
| B006   | some elements were left out             |
| B007   | the dataset doesn't match the SOP class |

## C-ECHO

"Are you there?" The SOP class is Verification, and there is no dataset. PS3.7 9.1.5,
9.3.5, PS3.4 A.

| ID            | Requirement                                                                  | From                          |
| ------------- | ---------------------------------------------------------------------------- | ----------------------------- |
| DIMSE-MSG-031 | Damsel must answer a C-ECHO with 0000, without touching storage or database. | PS3.7 9.1.5, Damsel, proposed |

## C-STORE

"Keep this image." The dataset is the image, in the context's transfer syntax. PS3.7
9.1.1, 9.3.1, PS3.4 B.

IDs that should be unique, worldwide or for one scanner, aren't always. So the same UID doesn't
prove that it is the same image.

| ID | Requirement | From |
| --- | --- | --- |
| DIMSE-MSG-032 | Damsel must answer 0000 only once the image is safely stored: it survives a crash or power loss right after the answer. Senders may delete their own copy. | PS3.4 B.2.2, Damsel, decided |
| DIMSE-MSG-033 | The dataset must be written to storage while it comes in, and never be held in memory as a whole. | Damsel, proposed |
| DIMSE-MSG-034 | An image must not be visible to anyone before it is complete. What came of an incomplete one must be deleted. | Damsel, proposed |
| DIMSE-MSG-035 | SOP Class UID (0008,0016) and SOP Instance UID (0008,0018) in the dataset must be the same as in the command. If not, the answer must be A900, and nothing is stored: we couldn't tell which image it is. | PS3.4 B.2.3, Damsel, proposed |
| DIMSE-MSG-036 | Damsel must keep every element as it came, also private and unknown ones, and must not check whether the image has all that its SOP class requires. The standard calls it storage level 2. | PS3.4 B.4.1.1, Damsel, proposed |
| DIMSE-MSG-037 | Damsel must not change elements. If it ever does, the answer must be the warning B000. Lossless compression isn't a change, and neither is what it does to the elements that describe the pixels. | PS3.4 B.4.1.3, Damsel, proposed |
| DIMSE-MSG-038 | If the same image comes again, the answer must be 0000. Senders repeat themselves when an answer got lost. It is the same if it has the same elements, apart from those that say how the pixels are encoded, and if the pixels are the same once decoded. If Damsel can't decode them, their bytes must be the same. | Damsel, proposed |
| DIMSE-MSG-039 | If a different image comes with a UID that is already stored, Damsel must keep the first one and answer C001. | Damsel, proposed |
| DIMSE-MSG-040 | If the image is stored but the connection broke before the answer, it must be kept. | Damsel, proposed |
| DIMSE-MSG-041 | Damsel must not read anything into the order of images, or take the end of an association as the end of a study. | PS3.4 B.4 |
| DIMSE-MSG-042 | The dataset on the wire must not have elements of group 0002. They belong to files only, so storage has to write them, with the transfer syntax of the context. If some come, Damsel must drop them, as an exception to DIMSE-MSG-036, and still answer 0000: they aren't part of the image. | PS3.7 6.3, PS3.5 7, Damsel, proposed |
| DIMSE-MSG-043 | As requester, Damsel must take a warning as stored, and log it. | PS3.4 B.2.3 |

## C-FIND

"Which studies do you have of this patient?" The dataset of the request is an
**identifier**: a list of elements to match or to fill in. Each match comes back as one
answer with an identifier of its own, and a last answer without one says that this was
all. PS3.7 9.1.2, 9.3.2, PS3.4 C.4.1.

```mermaid
sequenceDiagram
    participant W as Workstation (SCU)
    participant D as Damsel (SCP)
    W->>D: C-FIND-RQ, identifier: the search
    D->>W: C-FIND-RSP FF00, identifier: first match
    D->>W: C-FIND-RSP FF00, identifier: second match
    D->>W: C-FIND-RSP 0000, no identifier
```

How the matching works isn't part of this spec. See [Left out](index.md#left-out-for-now).

| ID | Requirement | From |
| --- | --- | --- |
| DIMSE-MSG-044 | Each match must be its own answer with FF00 or FF01 and an identifier. | PS3.4 C.4.1.3 |
| DIMSE-MSG-045 | The final answer must have no identifier. If nothing matches, it must be 0000, and the only answer. | PS3.4 C.4.1.3 |
| DIMSE-MSG-046 | If the search has an optional key that Damsel doesn't support, all pending answers must be FF01 instead of FF00, and must leave that key out. | PS3.4 C.4.1.1.4, C.2.2.1.3 |
| DIMSE-MSG-047 | The identifier must have Query/Retrieve Level (0008,0052), one of `PATIENT`, `STUDY`, `SERIES` and `IMAGE`, and answers must repeat it. Study Root has no `PATIENT`. | PS3.4 C.4.1.1.3, C.6.2 |
| DIMSE-MSG-048 | Answers must have Retrieve AE Title (0008,0054), with our AE title, which a C-MOVE for the match can be sent to. | PS3.4 C.4.1.1.3 |
| DIMSE-MSG-049 | Apart from these two and Specific Character Set (0008,0005), answers must only have elements that were asked for. | PS3.4 C.4.1.1.3 |
| DIMSE-MSG-050 | Answers with text beyond ASCII must name their character set in (0008,0005). | PS3.4 C.4.1.1.3 |
| DIMSE-MSG-051 | Identifiers must be in the transfer syntax of the context, unlike commands. | PS3.7 6.3 |
| DIMSE-MSG-052 | Answers should go out as they are found, without collecting them first. If the other side reads slowly, the search waits. | Damsel, proposed |
| DIMSE-MSG-053 | After a C-CANCEL, the final answer must be FE00. Answers that were already on their way may still come before it. | PS3.4 C.4.1.3 |

## C-MOVE

"Send these images to that system." The identifier lists UIDs, and the command names the
destination by AE title. Damsel looks up its address, opens **another** association to it,
and sends each image with a C-STORE. Each of those is a **sub-operation**. PS3.7 9.1.4,
9.3.4, PS3.4 C.4.2.

```mermaid
sequenceDiagram
    participant W as Workstation (SCU)
    participant D as Damsel
    participant V as Viewer (destination)
    W->>D: C-MOVE-RQ, destination VIEWER, identifier: one study
    D->>V: new association
    D->>V: C-STORE-RQ, first image
    V->>D: C-STORE-RSP 0000
    D->>W: C-MOVE-RSP FF00, 1 remaining, 1 completed
    D->>V: C-STORE-RQ, second image
    V->>D: C-STORE-RSP 0000
    D->>V: release
    D->>W: C-MOVE-RSP 0000, 2 completed
```

Often the workstation is the destination too. It then needs a listener of its own, and
Damsel has to know its address.

### Counts

| Count     | What it counts                                  | In pending (FF00) | In cancel (FE00) | In the other final answers |
| --------- | ----------------------------------------------- | ----------------- | ---------------- | -------------------------- |
| Remaining | not started yet                                 | must              | may              | must not                   |
| Completed | answered with success. Warnings aren't included | must              | must             | must                       |
| Failed    | answered with a failure, or not sent            | must              | must             | must                       |
| Warning   | answered with a warning                         | must              | must             | must                       |

PS3.4 C.4.2.1.6 to C.4.2.1.9 and C.4.2.3.1.

| ID | Requirement | From |
| --- | --- | --- |
| DIMSE-MSG-054 | Damsel must send all counts that the table requires, even if they are 0, and Remaining in FE00 as well. | PS3.4 C.4.2.1.6 to C.4.2.1.9, C.4.2.3.1 |
| DIMSE-MSG-055 | As requester, such as in tests, a missing count must be read as 0. dcm4chee leaves out those that are 0. | Damsel, proposed |
| DIMSE-MSG-056 | Damsel must not rely on the counts in pending answers, only on those in the final one. dcm4chee sometimes counts an image both as completed and as remaining. | Damsel, proposed |
| DIMSE-MSG-057 | A count that doesn't fit into 2 bytes must be sent as 65,535. | Damsel, proposed |

### The final status

| What happened                                    | Status |
| ------------------------------------------------ | ------ |
| All images got success                           | 0000   |
| No image matched                                 | 0000   |
| Some failed or got a warning, but not all failed | B000   |
| All failed: unreachable, or nothing was accepted | A702   |
| All failed for other reasons                     | C000   |
| It was cancelled                                 | FE00   |

| ID | Requirement | From |
| --- | --- | --- |
| DIMSE-MSG-058 | The final status must follow this table. | PS3.4 C.4.2.3.1, Damsel, proposed |
| DIMSE-MSG-059 | If nothing matches, the answer must be 0000 with all counts 0. The standard doesn't cover it. dcm4chee and dcmqrscp do the same, and Orthanc answers with a failure. | Damsel, proposed |
| DIMSE-MSG-060 | If at least one image failed, a final answer other than 0000 must have an identifier with Failed SOP Instance UID List (0008,0058). If none failed, there must be no identifier. | PS3.4 C.4.2.1.4.2 |
| DIMSE-MSG-061 | In Explicit VR, a list over 65,534 bytes, or about 1,000 UIDs, must be sent with the VR UN. UI has only 2 bytes for its length. | PS3.5 6.2.2 |

### Sending the images

| ID | Requirement | From |
| --- | --- | --- |
| DIMSE-MSG-062 | The identifier must have Query/Retrieve Level (0008,0052), and the key of that level: Patient ID (0010,0020), Study Instance UID (0020,000D), Series Instance UID (0020,000E) or SOP Instance UID (0008,0018). If not, the answer must be A900. | PS3.4 C.4.2.1.4.1, Damsel, proposed |
| DIMSE-MSG-063 | For studies, series and images, the key can be a list of UIDs, separated by backslashes. All of them must be sent. | PS3.4 C.4.2.2.1 |
| DIMSE-MSG-064 | Requesters must also send the keys of the levels above. Those that come must match too, or the image isn't sent. If they are missing or empty, the UID is enough to find the images, unless it is in several studies. Then we can't tell which one is meant, and the answer must be A900. | PS3.4 C.4.2.2.1, Damsel, proposed |
| DIMSE-MSG-065 | The destination must be looked up in `crates/directory`. An unknown one must be answered with A801 before anything is sent. | PS3.4 C.4.2.1.5, Damsel, proposed |
| DIMSE-MSG-066 | The images must go over another association than the C-MOVE, one where Damsel is the requester. | PS3.4 C.4.2.3.1 |
| DIMSE-MSG-067 | Each C-STORE for it must have Move Originator AE Title and Move Originator Message ID, with the calling AE title and Message ID of the C-MOVE. They let the destination tell what it asked for from what just arrives. | PS3.7 9.1.1.1.6, 9.1.1.1.7, Damsel, proposed |
| DIMSE-MSG-068 | The C-STOREs must have the priority of the C-MOVE. | PS3.4 C.4.2.1.2 |
| DIMSE-MSG-069 | Each matching image must be sent and counted once. | PS3.4 C.4.2.3.1 |
| DIMSE-MSG-070 | An image for whose SOP class no usable context was accepted must count as failed, and the others must still be sent. | PS3.4 C.4.2.3.1 |
| DIMSE-MSG-071 | If the association to the destination breaks, the rest must count as failed. Damsel should try one new association first. | PS3.4 C.4.2.3.1, Damsel, proposed |
| DIMSE-MSG-072 | Damsel should send a pending answer at most once a second, and at least every 10 seconds even if nothing changed. Requesters give up when they hear nothing. Both times are [settings](choices.md#timeouts). | PS3.4 C.4.2.3.1, Damsel, proposed |
| DIMSE-MSG-073 | If the requester is gone, by a release, an abort or a broken connection, Damsel must still send the rest, and log how it ended. A setting makes it stop after the image that is on its way instead. The standard leaves this open. | PS3.4 C.4.2.3.1, Damsel, decided |
| DIMSE-MSG-080 | Until such a C-MOVE ends, it must count as an open association of its requester. Otherwise a system could start any number of them by hanging up each time. | Damsel, proposed |

## C-CANCEL

"Stop that search or move." It names the request by Message ID. PS3.7 9.3.2.3, 9.3.4.3.

| ID | Requirement | From |
| --- | --- | --- |
| DIMSE-MSG-074 | C-CANCEL itself must not be answered. The open request gets its final answer, with FE00. | PS3.7 9.1.2.2, 9.1.4.2 |
| DIMSE-MSG-075 | A C-CANCEL for a request that isn't open, or is neither C-FIND nor C-MOVE, must be ignored. It can cross with the final answer. | Damsel, proposed |
| DIMSE-MSG-076 | After a C-CANCEL for a C-MOVE, Damsel must start no new image. The one on its way finishes and is counted, and the rest count as remaining. | PS3.4 C.4.2.3.1, Damsel, proposed |
| DIMSE-MSG-077 | After sending a C-CANCEL, Damsel must keep reading until the final answer, which can have any status. | PS3.4 C.4.1.2, C.4.2.2.1, Damsel, proposed |
