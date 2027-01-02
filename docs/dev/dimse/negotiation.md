---
last_updated: 2027-01-02
---

# DIMSE: negotiation

What the two sides agree on before the first message: names, presentation contexts and a
few options. Part of the [DICOM network protocol](index.md), which explains the words.
The bytes are in [PDUs](pdus.md#items).

There is one round. The requester offers, and the acceptor answers, with a smaller set or
a no. To change anything, open a new association.

## When to reject

Damsel checks a request in this order, and the first problem decides. The numbers are
those of the [A-ASSOCIATE-RJ](pdus.md#a-associate-rj-0x03). They come from the
standard. Which to use when, and the order, are proposed.

| Problem                                                          | Result | Source | Reason |
| ---------------------------------------------------------------- | ------ | ------ | ------ |
| Protocol version 1 isn't offered                                 | 1      | 2      | 2      |
| Damsel is stopping                                               | 2      | 3      | 1      |
| Too many [connections](choices.md#limits)                  | 2      | 3      | 2      |
| The application context isn't `1.2.840.10008.3.1.1.1`            | 1      | 1      | 2      |
| The called AE title isn't ours                                   | 1      | 1      | 7      |
| The calling AE title is unknown, and unknown ones aren't allowed | 1      | 1      | 3      |
| The [maximum length](pdus.md#the-maximum-length) is 1 to 7 | 1      | 1      | 1      |

| ID | Requirement | From |
| --- | --- | --- |
| DIMSE-NEG-001 | Damsel must reject in the cases of this table, with those numbers, and in that order. | Damsel, proposed |
| DIMSE-NEG-002 | Every rejection must be logged with both AE titles, the address and the reason. It is the most common problem when two systems are connected for the first time. | Damsel, proposed |
| DIMSE-NEG-003 | As requester, Damsel must not try again by itself after a rejection, whatever the result. Each new C-MOVE tries again, so once the other side is fixed, nothing has to be changed here. | Damsel, proposed |
| DIMSE-NEG-004 | As requester, Damsel must abort if the answer has another application context than the one it offered. | PS3.8 7.1.1.2, PS3.7 A.1 |

## AE titles

An AE title isn't a password: anyone can send any. It tells systems apart, and whoever
needs real protection needs TLS.

| ID | Requirement | From |
| --- | --- | --- |
| DIMSE-NEG-005 | Spaces before and after an AE title must be dropped before comparing. | PS3.5 6.2 |
| DIMSE-NEG-006 | Upper and lower case must be treated as different. | Damsel, proposed |
| DIMSE-NEG-007 | Damsel must never send an AE title that is empty, longer than 16 characters, or has characters other than printable ASCII without the backslash. | PS3.5 6.2 |
| DIMSE-NEG-008 | A received AE title that is empty or has other characters must be treated as unknown. | Damsel, proposed |
| DIMSE-NEG-009 | The called AE title must be checked against our own. Damsel can have several. | PS3.8 7.1.1.4, C.2 |
| DIMSE-NEG-010 | The calling AE title must be checked against the known systems. That list belongs to `crates/directory`. Unknown ones must be rejected by default, and a basic setting allows them. | PS3.8 7.1.1.3, Damsel, decided |

## Presentation contexts

The requester numbers its offers with odd IDs. Each names one SOP class and one or more
transfer syntaxes. The acceptor answers each ID with yes and one transfer syntax, or with
a no:

| Result | Meaning                         | When Damsel sends it (proposed)                        |
| ------ | ------------------------------- | ------------------------------------------------------ |
| 0      | accepted                        |                                                        |
| 1      | refused by the user             | this system may not use this SOP class                 |
| 2      | refused, no reason              | never                                                  |
| 3      | abstract syntax not supported   | Damsel knows the SOP class but doesn't offer it, or none is named. For unknown ones, DIMSE-NEG-031 |
| 4      | transfer syntaxes not supported | Damsel takes none of those offered                     |

### As acceptor

| ID | Requirement | From |
| --- | --- | --- |
| DIMSE-NEG-011 | The answer must have one result for each offered context, with the same ID. | PS3.8 7.1.1.14 |
| DIMSE-NEG-012 | An accepted context must name exactly one transfer syntax, and one of those that were offered. | PS3.8 9.3.3.2 |
| DIMSE-NEG-013 | Of the offered transfer syntaxes that Damsel takes, it must pick the first, except for DIMSE-NEG-030. Senders list the one they like best first, though the standard gives no meaning to the order. | Damsel, proposed |
| DIMSE-NEG-014 | A refused context must still hold a transfer syntax item, with the first one that was offered, or Implicit VR Little Endian if none was. Its value means nothing, but some receivers expect the item. | PS3.8 9.3.3.2, Damsel, proposed |
| DIMSE-NEG-015 | Damsel must accept Implicit VR Little Endian for every SOP class it offers. | PS3.5 10.1 |
| DIMSE-NEG-016 | If no context can be accepted, Damsel must still accept the association, with all contexts refused. That tells the other side why, which a rejection can't. | Damsel, proposed |
| DIMSE-NEG-017 | The same SOP class in several contexts must be accepted, each with its own answer. | PS3.8 7.1.1.13 |

### As requester

| ID | Requirement | From |
| --- | --- | --- |
| DIMSE-NEG-018 | Context IDs must be odd, from 1 to 255, and different. So there can be 128 at most. | PS3.8 9.3.2.2 |
| DIMSE-NEG-019 | For each SOP class, at least one context must offer Implicit VR Little Endian. Two exceptions: the image exists only in a lossy compression, or is too large to send without compression. | PS3.5 10.1 |
| DIMSE-NEG-020 | So to pass on an image that came with lossless compression, Damsel must be able to decompress it. | PS3.5 10.1 |
| DIMSE-NEG-021 | Damsel should offer the transfer syntax that the image is stored in, and all that it can convert it to without loss, each in a context of its own. Then it can choose, and uses the stored one if it can. If that is more than 128 contexts, the stored ones and Implicit VR Little Endian come first. | Damsel, proposed |
| DIMSE-NEG-022 | If a context for a lossless JPEG is offered, JPEG Lossless `1.2.840.10008.1.2.4.70` must be offered too. | PS3.5 10.2 |
| DIMSE-NEG-023 | Answers must be matched by ID, never by position. | PS3.8 7.1.1.14 |
| DIMSE-NEG-024 | An offer without an answer must be treated as refused. | Damsel, proposed |
| DIMSE-NEG-025 | If an answer names a transfer syntax that wasn't offered for that context, the context must be treated as refused. | Damsel, proposed |
| DIMSE-NEG-026 | Damsel must only send messages in an accepted context, with the SOP class and transfer syntax agreed for it. | PS3.8 7.1.1.13, PS3.7 D.3.2 |
| DIMSE-NEG-027 | If no usable context was accepted, Damsel must release the association and report which offers were refused and why. | Damsel, proposed |

### What Damsel accepts first

SOP classes:

| SOP class | UID | As acceptor | As requester |
| --- | --- | --- | --- |
| Verification | `1.2.840.10008.1.1` | yes | yes |
| Storage | all in PS3.4 [B.5](https://dicom.nema.org/medical/dicom/current/output/chtml/part04/sect_B.5.html), and the retired ones in B.6 | yes | yes, for C-MOVE |
| Patient Root, C-FIND | `1.2.840.10008.5.1.4.1.2.1.1` | yes | no |
| Patient Root, C-MOVE | `1.2.840.10008.5.1.4.1.2.1.2` | yes | no |
| Study Root, C-FIND | `1.2.840.10008.5.1.4.1.2.2.1` | yes | no |
| Study Root, C-MOVE | `1.2.840.10008.5.1.4.1.2.2.2` | yes | no |
| Unknown and private ones | any other | yes, for storing | yes, for C-MOVE |

Transfer syntaxes, for storing. For searches and moves, the first two are enough.

| Transfer syntax            | UID, where `…` is `1.2.840.10008.1.2`                  |
| -------------------------- | ------------------------------------------------------ |
| Implicit VR Little Endian  | `…`                                                    |
| Explicit VR Little Endian  | `….1`                                                  |
| Encapsulated, uncompressed | `….1.98`                                               |
| Deflated                   | `….1.99`                                               |
| JPEG                       | `….4.50`, `….4.51`, `….4.57`, `….4.70`                 |
| JPEG-LS                    | `….4.80`, `….4.81`                                     |
| JPEG 2000                  | `….4.90` to `….4.93`                                   |
| HTJ2K                      | `….4.201` to `….4.203`                                 |
| JPEG XL                    | `….4.110` to `….4.112`                                 |
| Video                      | `….4.100` to `….4.108`, and `….4.100.1` to `….4.106.1` |
| RLE                        | `….5`                                                  |
| Deflated frames            | `….8.1`                                                |

| ID | Requirement | From |
| --- | --- | --- |
| DIMSE-NEG-028 | For storing, Damsel must accept these transfer syntaxes, even those that it can't decompress. It keeps the bytes as they came, and refusing would lose the image. Passing one on may then need a decoder, see DIMSE-NEG-020. | Damsel, decided |
| DIMSE-NEG-029 | Damsel must refuse transfer syntaxes that only point to the pixels instead of holding them: `….4.94`, `….4.95`, `….4.204`, `….4.205` and `….7.1` to `….7.3`. The place they point to can be gone tomorrow. | Damsel, proposed |
| DIMSE-NEG-030 | Damsel must accept Explicit VR Big Endian `….2` for storing, but only if nothing else that it takes is offered for that SOP class. It was retired in 2006, and whoever offers it must offer Implicit VR Little Endian too. Some may not, and refusing would lose their images. Damsel must never offer it. | PS3.5 A.3, 10.1, Damsel, proposed |
| DIMSE-NEG-031 | Damsel must accept SOP classes that it doesn't know for storing, also private ones, if the name is a valid UID. Refusing would lose their images. The log must name them. A setting refuses them instead, with result 3. An offer doesn't say what a SOP class is for, so if it isn't for storing, the request fails later, with DIMSE-MSG-024 or DIMSE-MSG-025. | PS3.4 B.4.1.2, Damsel, decided |

## Options

The sub-items of user information. The first version handles the first three.

| Item   | What it is                     | As acceptor                         | As requester |
| ------ | ------------------------------ | ----------------------------------- | ------------ |
| `0x51` | maximum length                 | keep to it, and send our own        | the same     |
| `0x52` | implementation class UID       | log it, and send our own            | the same     |
| `0x55` | implementation version name    | log it, and send our own            | the same     |
| `0x53` | asynchronous operations window | no answer: one request at a time    | don't send   |
| `0x54` | role selection                 | no answer: the requester is the SCU | don't send   |
| `0x56` | extended negotiation           | no answer: no options               | don't send   |
| `0x57` | common extended negotiation    | ignore it. There is no answer to it | don't send   |
| `0x58` | user identity                  | no answer, even if one is asked for | don't send   |
| other  |                                | skip                                | skip         |

| ID | Requirement | From |
| --- | --- | --- |
| DIMSE-NEG-032 | Damsel must leave out the answers to `0x53`, `0x54`, `0x56` and `0x58`. Each then has its default, as in the table. | PS3.7 D.3.3.3, D.3.3.4, D.3.3.5, D.3.3.7 |
| DIMSE-NEG-033 | An answer to an option that wasn't offered must not be sent, and must be ignored if it comes. | PS3.7 D.3.3.3, D.3.3.4, D.3.3.5, Damsel, proposed |
| DIMSE-NEG-034 | Damsel must send its implementation class UID. It must be the same for all installations, and under a root that belongs to us. | PS3.7 D.3.3.2 |
| DIMSE-NEG-035 | Damsel should also send a version name, `DAMSEL_` and the version, cut to 16 characters. | PS3.7 D.3.3.2, Damsel, proposed |
| DIMSE-NEG-036 | A missing implementation class UID must be tolerated, though the item is required: nothing depends on it. | Damsel, proposed |
| DIMSE-NEG-037 | The behavior of Damsel must not depend on the other side's implementation UID or name. They are for logs. | Damsel, proposed |
| DIMSE-NEG-038 | The contents of a user identity item must never be logged: it can be a password. | Damsel, proposed |

Role selection is needed for C-GET, and for storage commitment results that come on a
new association. Common extended negotiation would tell Damsel which unknown SOP classes
are for storing (PS3.4 B.4.1.2).
