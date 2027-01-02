---
last_updated: 2027-01-02
---

# The DICOM network protocol

What `crates/dimse` gets built from. None of it is built yet.

DIMSE (DICOM Message Service Element) is how scanners, workstations and PACSs send
each other images and searches over TCP. DICOM is the standard for medical images.

| Page                                | What it answers                                   |
| ----------------------------------- | ------------------------------------------------- |
| [PDUs](dimse-pdus.md)               | Which bytes go over the wire                      |
| [Connection](dimse-connection.md)   | Who may say what when, and how a connection ends  |
| [Negotiation](dimse-negotiation.md) | What both sides agree on before the first message |
| [Messages](dimse-messages.md)       | Storing, searching, moving, and their answers     |
| [Open choices](dimse-choices.md)    | Limits, timeouts, and how real systems behave     |
| [Examples](dimse-examples.md)       | Real messages, byte by byte, to test against      |

## One image, from connect to close

A scanner sends one image to Damsel. Everything happens on one TCP connection.

```mermaid
sequenceDiagram
    participant S as Scanner (SCU, requester)
    participant D as Damsel (SCP, acceptor)
    S->>D: TCP connect
    S->>D: A-ASSOCIATE-RQ: I'm SCANNER, you're DAMSEL,<br/>I want to store CT images, in this or that encoding
    D->>S: A-ASSOCIATE-AC: fine, in this encoding
    S->>D: P-DATA-TF: C-STORE-RQ command, "an image follows"
    loop until the image is sent
        S->>D: P-DATA-TF: a piece of the image
    end
    Note over D: Store the image safely
    D->>S: P-DATA-TF: C-STORE-RSP command, status 0000 (success)
    S->>D: A-RELEASE-RQ: I'm done
    D->>S: A-RELEASE-RP: so am I
    S->>D: TCP close
```

A scanner can send many images before it releases. To ask for images, a workstation
opens a connection to Damsel and sends a C-MOVE. Damsel then opens **another**
connection, to the system that the C-MOVE names, and stores the images there. So Damsel
plays both roles.

## Words

| Word | Meaning |
| --- | --- |
| **AE** (Application Entity) | A program that speaks DICOM. Its **AE title** is its name, up to 16 characters. |
| **Association** | The conversation on one TCP connection, from agreeing on terms to release or abort. |
| **Requester**, **acceptor** | Who opened the connection, and who took it. |
| **SCU**, **SCP** | Service Class User and Provider: who asks for something to be done, and who does it. Normally the requester is the SCU. |
| **PDU** (Protocol Data Unit) | One packet of the lower layer. There are seven types. |
| **PDV** (Presentation Data Value) | A piece of a command or dataset, inside a PDU. |
| **UID** | A worldwide unique ID: numbers with dots, up to 64 characters, such as `1.2.840.10008.1.1`. |
| **Dataset** | An image, a search or a search result: a list of elements, each with a tag, a length and a value. |
| **Tag** | The number of an element, written as group and element in hex: (0010,0020) is Patient ID. |
| **VR** (Value Representation) | The type of an element's value, in two letters: UI is a UID, US a 16-bit number. |
| **Command set** | The few elements that say what to do, such as "store this". Written like a dataset, but always in one encoding. |
| **Message** | A command set, and the dataset that may follow it. |
| **SOP class** | A kind of thing plus what you can do with it, as a UID: "store CT images". A **SOP instance** is one image or other object, with a UID of its own. |
| **Abstract syntax** | What a connection wants to do. Always a SOP class in this spec. |
| **Transfer syntax** | How a dataset is encoded: byte order, whether VRs are written out, compression. Also a UID. |
| **Presentation context** | One abstract syntax with the transfer syntax agreed for it. Every PDV says which one it belongs to. |
| **Identifier** | The dataset of a C-FIND or C-MOVE: what to look for, or what was found. |

"Event", "state" and "action" are explained in [Connection](dimse-connection.md).

## Four layers

| Layer       | Turns                                     | Knows about                       |
| ----------- | ----------------------------------------- | --------------------------------- |
| PDUs        | bytes into PDUs and back                  | lengths and field values          |
| Connection  | (state, event) into (state, actions)      | order, timers, aborts             |
| Negotiation | an offer into an answer                   | AE titles, SOP classes, encodings |
| Messages    | PDVs into messages, requests into answers | commands, statuses, counts        |

None of the four needs a socket or a clock, so each can be tested and modelled alone.
A thin driver around them reads, writes and keeps time.

## Requirements

Each one has an ID that never changes, such as `DIMSE-PDU-004`, for tests and models to
name. A dropped ID is not used again, and a new one gets the next free number.

- **Must**: Damsel is wrong without it. **Should**: leave it out only for a reason that
  is written down.
- The last column says where it comes from:
  - **PS3.8 9.3.1**: part 8 of the standard, section 9.3.1.
  - **Damsel, decided**: our own rule, and settled.
  - **Damsel, proposed**: our own rule, but open until someone builds or changes it.
  - With both, the standard gives the rule or the freedom, and the details are ours.

Tables of bytes, states and statuses come from the standard as well, and each says from
which section. Numbers in hex are written `0x01`, or without the `0x` in statuses and
tags.

The standard is [PS3](https://dicom.nema.org/medical/dicom/current/output/chtml/), and
this was written from edition **2026e**. The parts we need are
[PS3.8](https://dicom.nema.org/medical/dicom/current/output/chtml/part08/PS3.8.html)
(PDUs and connection),
[PS3.7](https://dicom.nema.org/medical/dicom/current/output/chtml/part07/PS3.7.html)
(messages),
[PS3.4](https://dicom.nema.org/medical/dicom/current/output/chtml/part04/PS3.4.html)
(storing and searching) and
[PS3.5](https://dicom.nema.org/medical/dicom/current/output/chtml/part05/PS3.5.html)
(encoding). It is copyrighted: refer to it, don't paste from it.

## Left out for now

| What | Why it can wait |
| --- | --- |
| **Storage commitment** | The first to add. A sender asks the PACS to take responsibility for a list of images, and may delete its own copies once the PACS says yes. C-STORE promises less: only that the image was stored, for some time. Needs N-ACTION and N-EVENT-REPORT (PS3.4 J). |
| **C-GET** | Like C-MOVE, but the images come back on the same connection. Needs role selection. |
| **N- services** | N-CREATE, N-SET, N-GET, N-ACTION, N-DELETE and N-EVENT-REPORT. Used for storage commitment, printing and procedure steps. |
| **Modality worklist**, **procedure steps** | What a scanner should do next, and what it did. That is for the system that plans the work. |
| **How a search matches** | C-FIND's wildcards, ranges and keys (PS3.4 C.2.2.2 and C.6) need a page of their own. This spec only covers its messages. See also [where we differ](dicom-differences.md). |
| **Several requests at once** | The asynchronous operations window. One at a time is the default that everyone supports. |
| **Extended negotiation** | Lets a searcher skip levels or ask for fuzzy names. Without it, the plain rules hold. |
| **User identity** | Names, passwords and tokens in the association request. |
| **TLS** | Same bytes, inside TLS, normally on port 2762. [`apps/proxy`](../../README.md#layout) is to add it. The rules are in [PS3.15 B.12](https://dicom.nema.org/medical/dicom/current/output/chtml/part15/sect_B.12.html). |
| **DICOMweb** | The HTTP way to do the same. A separate protocol. |
