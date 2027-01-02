---
last_updated: 2027-01-02
---

# DIMSE: open choices

What the standard leaves open, what Damsel does about it, and how real systems behave. Where the
standard doesn't decide, or a system breaks it, we go by our [principles](../principles.md).
Part of the [DICOM network protocol](index.md).

## Settings

| ID | Requirement | From |
| --- | --- | --- |
| DIMSE-LIM-001 | Every limit and timeout on this page must be a setting in the "advanced" section, with a default that works, so that nobody has to open it. The basic settings are only what people need, such as addresses and AE titles. | Damsel, decided |
| DIMSE-LIM-002 | Damsel must log the values it uses when it starts, without passwords and keys. | Damsel, proposed |
| DIMSE-LIM-003 | When a limit or timeout ends something, the log must name it, its value and its setting. | Damsel, proposed |

## Limits

Without them, one broken or hostile system can use up the memory or connections of all
others. All are proposed, except for DIMSE-LIM-012, which is decided.

| ID | Requirement | Default | Over it | Why this number |
| --- | --- | --- | --- | --- |
| DIMSE-LIM-004 | The number of open associations must be limited. | 256 | reject with 2, 3, 2 | Far more than a hospital's scanners need at once. Memory stays under about 420 MB, if each uses all it may |
| DIMSE-LIM-005 | The number of open associations with the same calling AE title from the same address must be limited. | 32 | reject with 2, 3, 2 | One system can't lock out the others, not even by using the AE title of another |
| DIMSE-LIM-006 | The number of TCP connections must be limited too, as some have no association: they wait for their request or rejection. | 512 | close at once | Twice the associations, so that the ones over the limit still get a proper rejection |
| DIMSE-LIM-026 | Of those, the ones from the same address that have sent no whole request yet must be limited too. | 32 | close at once | A request takes milliseconds, so nobody needs many. Otherwise one system could take all 512 without even saying who it is |
| DIMSE-LIM-007 | The maximum length that Damsel announces must be limited. | 131,072 | invalid PDU | The most that DCMTK's tools take too. Longer ones hardly save anything |
| DIMSE-LIM-008 | The length of the P-DATA-TFs that Damsel sends must be limited, even if the other side takes more. | 131,072 |  | The same |
| DIMSE-LIM-009 | All PDUs except P-DATA-TF must be limited. | 1 MiB | invalid PDU | An A-ASSOCIATE-RQ for 128 contexts with 40 transfer syntaxes each needs about 350 KB |
| DIMSE-LIM-010 | Command sets must be limited. | 64 KiB | abort, source 0 | They normally take 100 to 200 bytes |
| DIMSE-LIM-011 | The identifier of a C-FIND or C-MOVE must be limited, and so must a dataset that Damsel only throws away (DIMSE-MSG-012, DIMSE-MSG-024). | 1 MiB | DIMSE-LIM-028, with C000 for an identifier | Room for a list of 16,000 UIDs |
| DIMSE-LIM-012 | The dataset of a C-STORE must be limited. | 64 GiB | DIMSE-LIM-028, with A700 | No image comes near, but a sender that never stops shouldn't fill the disk |
| DIMSE-LIM-013 | The nesting of sequences must be limited, and reading them must not use the call stack. | 64 | C000 | Real ones have fewer than 10 |
| DIMSE-LIM-014 | If a dataset is deflated, its limit must count the bytes after inflating. |  | as above | A few KB can inflate to gigabytes |
| DIMSE-LIM-029 | What Damsel reads ahead while it is busy with something else must be limited. | 256 KiB | read no more until there is room | Two of the longest P-DATA-TFs. A C-CANCEL or an abort needs far less |

## Timeouts

All are proposed.

| ID | Requirement | Default | After it | Why this number |
| --- | --- | --- | --- | --- |
| DIMSE-LIM-015 | The [ARTIM timer](connection.md#the-timer) must run while we wait for an A-ASSOCIATE-RQ, or for the other side to close. | 30 s | close | Both take milliseconds unless something is wrong |
| DIMSE-LIM-016 | Opening a TCP connection must have a timeout. | 10 s | report: unreachable | A system that is there answers in under a second. A closed firewall never does |
| DIMSE-LIM-017 | Waiting for the answer to our A-ASSOCIATE-RQ must have a timeout. | 30 s | abort | Some look up the caller first |
| DIMSE-LIM-018 | Waiting for the A-RELEASE-RP must have a timeout. | 30 s | abort | The same as ARTIM |
| DIMSE-LIM-019 | An association on which nothing is open must end if no request comes. | 10 min | abort | Some senders keep one open between images. It must not hold its place forever |
| DIMSE-LIM-020 | Once a PDU or a message has begun, each pause between its bytes must be limited. | 60 s | abort | A slow network has pauses of seconds, not minutes. There is no limit on the whole message: an image can take an hour |
| DIMSE-LIM-021 | If the other side doesn't take our bytes, each pause must be limited too. | 60 s | abort | The same. A reader that shows results to a person may be slow, but not that slow |
| DIMSE-LIM-022 | After a C-STORE was sent, waiting for its answer must have a timeout. | 5 min | abort, the image counts as failed | Some compress or check an image first |
| DIMSE-LIM-023 | While Damsel itself works on a request, a timeout must not end the association. |  |  | A large C-MOVE takes hours. Broken connections are noticed by reading and DIMSE-CON-024 |
| DIMSE-LIM-027 | TCP keepalive must ask a silent side whether it is still there: after this time, then again at this interval, and give up after this many without an answer. | 60 s, 10 s, 6 | the connection is broken | Noticed within 2 minutes. Most systems only begin to ask after 2 hours |
| DIMSE-LIM-030 | The pending answers of a C-MOVE must have a shortest and a longest time between them. | 1 s, 10 s | | Often enough to show progress, and for requesters that give up after half a minute |

## What happens if

| Situation                                             | What Damsel does                                | Where         |
| ----------------------------------------------------- | ----------------------------------------------- | ------------- |
| Unknown item in an A-ASSOCIATE                        | skips it                                        | DIMSE-PDU-005 |
| Item that should come once comes twice                | goes on if both are the same, else aborts       | DIMSE-PDU-038, DIMSE-PDU-040 |
| Offered context without an abstract or transfer syntax | refuses only that context                       | DIMSE-PDU-041, DIMSE-PDU-042 |
| Maximum length is missing or has a wrong size         | takes 16,384                                    | DIMSE-PDU-020 |
| Release of a wrong length                             | takes it                                        | DIMSE-PDU-010 |
| User information is missing                           | goes on without it                              | DIMSE-PDU-039 |
| Unknown PDU type                                      | aborts                                          | DIMSE-PDU-009 |
| Unknown element in a command                          | skips it                                        | DIMSE-MSG-007 |
| Required element is missing in a command              | goes on if its value can be known, else C000    | DIMSE-MSG-009 |
| Unknown operation                                     | answers 0211, and the association goes on       | DIMSE-MSG-024 |
| Unknown or private SOP class                          | stores its images. Can be turned off            | DIMSE-NEG-031 |
| Wrong called AE title                                 | rejects                                         | DIMSE-NEG-009 |
| Unknown calling AE title                              | depends on the setting. By default: rejects     | DIMSE-NEG-010 |
| No offered context fits                               | accepts the association, refuses the contexts   | DIMSE-NEG-016 |
| Dataset names another class or image than the command | reads it all, stores nothing, answers A900      | DIMSE-MSG-035 |
| Dataset lacks elements that its class requires        | stores it                                       | DIMSE-MSG-036 |
| Dataset can't be read                                 | answers C000, and the association goes on       | DIMSE-MSG-022 |
| Disk is full                                          | reads the dataset to the end, answers A700      | DIMSE-MSG-022 |
| Dataset never ends                                    | answers early, aborts 30 seconds later          | DIMSE-LIM-028 |
| Dataset has elements of group 0002                    | drops them                                      | DIMSE-MSG-042 |
| A-RELEASE-RQ in the middle of a message               | aborts                                          | DIMSE-CON-017 |
| Peer vanishes in the middle of an image               | deletes the part it has                         | DIMSE-MSG-034 |
| Peer vanishes after the image, before the answer      | keeps the image                                 | DIMSE-MSG-040 |
| Peer vanishes during a search                         | stops the search                                | DIMSE-LIM-024 |
| Requester of a C-MOVE vanishes                        | sends the rest. Can be turned off               | DIMSE-MSG-073 |
| Destination of a C-MOVE vanishes                      | tries once more, then counts the rest as failed | DIMSE-MSG-071 |
| Damsel stops                                          | see DIMSE-LIM-025                               | DIMSE-LIM-025 |

| ID | Requirement | From |
| --- | --- | --- |
| DIMSE-LIM-024 | If the other side of a C-FIND is gone, the search must stop. | Damsel, proposed |
| DIMSE-LIM-025 | When Damsel stops, it must reject new associations, let open C-STOREs finish and get their answers for up to 30 seconds, and then abort what is left. | Damsel, proposed |
| DIMSE-LIM-028 | If a dataset goes over its limit, Damsel must delete what it has of it and answer right away, with an Error Comment that names the limit. Then it reads on without keeping anything. If the dataset ends, the association goes on. If it still comes after 30 seconds, which is a setting, Damsel must abort. With a dataset that is only thrown away, the answer is the usual one. | Damsel, decided for C-STORE, else proposed |

## How real systems behave

Seen by our harness in [`tests/e2e/`](../../../tests/e2e) with dcm4chee, Orthanc and DCMTK's `dcmqrscp`,
or while writing this spec with DCMTK 3.7.0. Damsel must be able to work with all of it. What each
does with every forbidden PDU is in
[accepted.rs](../../../tests/e2e/src/protocol/accepted.rs), where it isn't what we do.

| System | What it does |
| --- | --- |
| dcm4chee | Leaves out counts that are 0 in C-MOVE answers, though they are required |
| dcm4chee | Now and then counts an image both as completed and as remaining in a pending C-MOVE answer |
| dcm4chee | Splits messages into pieces of odd length, and takes a P-DATA-TF over its own maximum length |
| Orthanc | Ends a C-MOVE that matches nothing with a failure. dcm4chee and `dcmqrscp` say success |
| All three | Take anyone's calling AE title, as they are set up here. Only Orthanc turns down an empty one and one with a backslash as it should |
| Orthanc | Takes any called AE title |
| `dcmqrscp` | Doesn't know its own AE title with spaces before it |
| `dcmqrscp` | Picks Explicit VR Little Endian, even if it isn't offered first |
| DCMTK | Refuses images in a transfer syntax that it doesn't take with result 3 instead of 4, and leaves the name out of every refusal |
| dcm4chee | Answers the options of an association request, such as the asynchronous operations window |
| All three | As requester, go on if the answer has another application context, where an A-ABORT is due |
| All three | Say success to a different image with a UID that they already have. dcm4chee and `dcmqrscp` replace the first one with it, Orthanc keeps the first |
| All three | Abort if they don't know an operation, and take a Message ID of 4 bytes |
| DCMTK | Aborts if a required element other than the Group Length is missing in a command, or if a C-ECHO or C-CANCEL has a dataset |
| dcm4chee | Stores an image even if its dataset and its command name different ones |
| dcm4chee | Announces a dataset with 0x0000 instead of 0x0001 |
| All three | Store an image in the context of a C-ECHO. If the SOP class in the command isn't that of the context, dcm4chee stores it too, and DCMTK answers A900 instead of 0122 |
| Orthanc, `dcmqrscp` | Accept Explicit VR Big Endian, even where Implicit VR Little Endian is offered too. dcm4chee refuses it |
| All three | Refuse SOP classes that they don't know, as they are set up here |
| `dcmqrscp` | Answers a search with unsupported optional keys with FF00, where FF01 is due |
| `dcmqrscp` | Stops a C-MOVE after the image on its way if the requester is gone. The [standard](https://dicom.nema.org/medical/dicom/current/output/chtml/part04/sect_C.4.2.3.html) leaves it open |
| `dcmqrscp` | Takes 16 associations at once by default |
| `dcmqrscp` | Closes the connection right after an A-ASSOCIATE-RJ, instead of waiting for the other side |
| DCMTK | Aborts when it gets a piece of odd length |
| All three | Close the connection or stay silent after an invalid request, where an A-ABORT is due |
| DCMTK | Answers a release in the middle of a message as if nothing was wrong |
| DCMTK | After it asked for the release, closes the connection if anything but the answer comes, such as data or a release from the other side |
| dcm4chee | Closes the connection soon after it answered a release, instead of waiting for the other side |
| All three | Close it then if anything else comes, where data has to be ignored and a request gets an A-ABORT |
| DCMTK | Sends `0xFF` in byte 6 of each offered presentation context, which is reserved |
| DCMTK | The requester of a release closes the connection, as in the [table](../../../tests/tla/dimse/state_machine.qnt) |
| Docker Desktop | Drops some later connections to a container if the side that answers the release closes first |
| PACSs | Turn down transfer syntaxes that they don't take, so a sender has to offer Implicit VR Little Endian too, and convert |

## Where the standard is unclear

| Question                                                  | What it says                                                                                           | What we do                                     |
| --------------------------------------------------------- | ------------------------------------------------------------------------------------------------------ | ---------------------------------------------- |
| What an empty cell of the state table means               | nothing                                                                                                | [Empty cells](connection.md#empty-cells) |
| Whether user information items have an order              | PS3.8 9.3.1 wants increasing types, 9.3.2.3 says any order                                             | DIMSE-PDU-006, DIMSE-PDU-007                   |
| The source of an A-ABORT after an invalid PDU             | 9.2.2 gives source 0 in Sta2, 2 in the others, and none for AA-7                                       | DIMSE-CON-019, DIMSE-CON-020                   |
| Whether the context's transfer syntax applies to commands | PS3.8 E.2 can be read that way. PS3.7 6.3.1 is clear that it doesn't                                   | DIMSE-MSG-001                                  |
| Whether the final answer of a C-MOVE needs counts         | PS3.7 9.1.4.1 allows leaving them out, PS3.4 C.4.2.1 doesn't                                           | DIMSE-MSG-054                                  |
| Whether FE00 needs the completed count                    | PS3.4 C.4.2.1.7 says it may be there, C.4.2.3.1 says it is                                             | DIMSE-MSG-054                                  |
| Whether a failed C-MOVE always lists failed images        | PS3.4 C.4.2.1.4.2 requires the list for every failure, and forbids it if no image failed, as with A801 | DIMSE-MSG-060                                  |
| A C-MOVE that matches nothing                             | nothing. "All succeeded" and "all failed" are both true                                                | DIMSE-MSG-059                                  |
| A C-MOVE of more than 65,535 images                       | nothing. The counts have 2 bytes                                                                       | DIMSE-MSG-057                                  |
| A dataset that doesn't match its class                    | PS3.4 B.2.3 has a failure (A9xx) and a warning (B007) with the same meaning                            | DIMSE-MSG-035                                  |
