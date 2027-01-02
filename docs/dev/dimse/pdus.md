---
last_updated: 2027-01-02
---

# DIMSE: PDUs

Everything on the connection is a PDU: a type, a length and contents. Two of the seven
types open an association with a list of **items**, and one carries all the data.
Part of the [DICOM network protocol](index.md), which explains the words.

Offsets start at 0. The standard counts from 1.

## Rules for all PDUs

| ID | Requirement | From |
| --- | --- | --- |
| DIMSE-PDU-001 | Numbers in PDUs and their items must be big endian. | PS3.8 9.3.1 |
| DIMSE-PDU-002 | The length in a PDU or item must count the bytes after the length field, up to the end of that PDU or item. | PS3.8 9.3.2 |
| DIMSE-PDU-003 | Reserved bytes must be sent as 0, except where a table says otherwise. | PS3.8 9.3.2 |
| DIMSE-PDU-004 | Reserved bytes must not be checked. DCMTK sends `0xFF` in one of them. | PS3.8 9.3.2 |
| DIMSE-PDU-005 | An item of an unknown type must be skipped, using its length. | PS3.8 9.3.1, D.2 |
| DIMSE-PDU-006 | Items must be sent in increasing order of their type. For the sub-items of user information, some old systems rely on that. | PS3.8 9.3.1, 9.3.2.3 |
| DIMSE-PDU-007 | The sub-items of user information must be accepted in any order. | PS3.8 9.3.2.3 |
| DIMSE-PDU-008 | All other items must be accepted in any order too. | Damsel, proposed |
| DIMSE-PDU-009 | A PDU of an unknown type must become the event `InvalidPdu` of the [state table](../../../tests/tla/dimse/state_machine.qnt). | PS3.8 9.2.3 |
| DIMSE-PDU-010 | A PDU that is invalid must become `InvalidPdu` too. That means: a length that the tables below don't allow, an item that runs past the end of its parent or ends in the middle of a field, or a required item that is missing. Five may be missing: see DIMSE-PDU-020, DIMSE-PDU-039, DIMSE-PDU-041, DIMSE-PDU-042 and DIMSE-NEG-036. | PS3.8 9.2.3, Damsel, proposed |
| DIMSE-PDU-011 | The length of a PDU must be checked against the [limits](choices.md#limits) before reserving memory for it. | Damsel, proposed |
| DIMSE-PDU-012 | A PDU must be accepted in any number of TCP reads, and several PDUs in one read. | Damsel, proposed |
| DIMSE-PDU-013 | UIDs in PDUs must be sent without padding, unlike those in commands and datasets. | PS3.8 F.1, PS3.5 9.1 |
| DIMSE-PDU-014 | NULs at the end of a UID must be dropped before comparing. Spaces must not: the name is unknown then. The three PACSs we test do the same. | Damsel, proposed |
| DIMSE-PDU-038 | If an item that may come once comes again with the same contents, it must count once. For presentation contexts, that is once per ID. | Damsel, decided |
| DIMSE-PDU-039 | If user information is missing, the PDU must be read as if only its sub-items were. | Damsel, decided |
| DIMSE-PDU-040 | If an item that may come once comes again with other contents, the PDU must be treated as invalid. Another system could go by the other one, which can [get around a check](../principles.md). | Damsel, proposed |
| DIMSE-PDU-041 | If an offered presentation context has no abstract syntax, only that context must be refused, with result 3. The three PACSs we test do the same. | Damsel, decided |
| DIMSE-PDU-042 | If an offered presentation context has an abstract syntax but no transfer syntax, only that context must be refused, with result 4. | Damsel, proposed |

## The seven types

| Type   | PDU                                    | Sent by   | Length |
| ------ | -------------------------------------- | --------- | ------ |
| `0x01` | [A-ASSOCIATE-RQ](#a-associate-rq-0x01) | requester | varies |
| `0x02` | [A-ASSOCIATE-AC](#a-associate-ac-0x02) | acceptor  | varies |
| `0x03` | [A-ASSOCIATE-RJ](#a-associate-rj-0x03) | acceptor  | 4      |
| `0x04` | [P-DATA-TF](#p-data-tf-0x04)           | both      | varies |
| `0x05` | [A-RELEASE-RQ](#a-release-rq-0x05)     | both      | 4      |
| `0x06` | [A-RELEASE-RP](#a-release-rp-0x06)     | both      | 4      |
| `0x07` | [A-ABORT](#a-abort-0x07)               | both      | 4      |

In the tables, "ignore" means: accept every value. "Invalid" means: see
DIMSE-PDU-010.

### A-ASSOCIATE-RQ (0x01)

"Let's talk." PS3.8 9.3.2, table 9-11.

| Offset | Size | Field            | Value                                       | Another value                                                              |
| ------ | ---- | ---------------- | ------------------------------------------- | -------------------------------------------------------------------------- |
| 0      | 1    | Type             | `0x01`                                      | another PDU                                                                |
| 1      | 1    | Reserved         | 0                                           | ignore                                                                     |
| 2      | 4    | Length           | at least 68                                 | invalid                                                                    |
| 6      | 2    | Protocol version | a bit for each version: 1 is version 1      | only check bit 0. If it's 0, [reject](negotiation.md#when-to-reject) |
| 8      | 2    | Reserved         | 0                                           | ignore                                                                     |
| 10     | 16   | Called AE title  | who the requester wants, padded with spaces | see [AE titles](negotiation.md#ae-titles)                            |
| 26     | 16   | Calling AE title | who the requester is, padded with spaces    | see [AE titles](negotiation.md#ae-titles)                            |
| 42     | 32   | Reserved         | 0                                           | ignore                                                                     |
| 74     | rest | Items            | the [items](#items) below                   |                                                                            |

### A-ASSOCIATE-AC (0x02)

"Yes, and this is what I take." PS3.8 9.3.3, table 9-17.

| Offset | Size | Field            | Value                               | Another value                        |
| ------ | ---- | ---------------- | ----------------------------------- | ------------------------------------ |
| 0      | 1    | Type             | `0x02`                              | another PDU                          |
| 1      | 1    | Reserved         | 0                                   | ignore                               |
| 2      | 4    | Length           | at least 68                         | invalid                              |
| 6      | 2    | Protocol version | 1                                   | only check bit 0. If it's 0, invalid |
| 8      | 2    | Reserved         | 0                                   | ignore                               |
| 10     | 16   | Reserved         | the same 16 bytes as in the request | ignore                               |
| 26     | 16   | Reserved         | the same 16 bytes as in the request | ignore                               |
| 42     | 32   | Reserved         | the same 32 bytes as in the request | ignore                               |
| 74     | rest | Items            | the [items](#items) below           |                                      |

| ID            | Requirement                                                                                         | From        |
| ------------- | --------------------------------------------------------------------------------------------------- | ----------- |
| DIMSE-PDU-015 | Bytes 10 to 73 of the A-ASSOCIATE-AC must be copied from the request as they are, padding included. The three PACSs we test send 0 in bytes 42 to 73 instead, so a requester must not count on them. | PS3.8 9.3.3 |

### A-ASSOCIATE-RJ (0x03)

"No." PS3.8 9.3.4, table 9-21.

| Offset | Size | Field    | Value                                                                               | Another value                 |
| ------ | ---- | -------- | ----------------------------------------------------------------------------------- | ----------------------------- |
| 0      | 1    | Type     | `0x03`                                                                              | another PDU                   |
| 1      | 1    | Reserved | 0                                                                                   | ignore                        |
| 2      | 4    | Length   | 4                                                                                   | invalid                       |
| 6      | 1    | Reserved | 0                                                                                   | ignore                        |
| 7      | 1    | Result   | 1 permanent, 2 transient                                                            | read as permanent             |
| 8      | 1    | Source   | 1 service user, 2 service provider (association), 3 service provider (presentation) | keep the number for the error |
| 9      | 1    | Reason   | depends on the source, see below                                                    | keep the number for the error |

| Source | Reason | Meaning                           |
| ------ | ------ | --------------------------------- |
| 1      | 1      | no reason given                   |
| 1      | 2      | application context not supported |
| 1      | 3      | calling AE title not recognized   |
| 1      | 7      | called AE title not recognized    |
| 2      | 1      | no reason given                   |
| 2      | 2      | protocol version not supported    |
| 3      | 1      | temporary congestion              |
| 3      | 2      | local limit exceeded              |

All other reasons are reserved. The "service user" is the program, here Damsel's own
rules about who may connect. The "service provider" is the protocol code underneath.

### P-DATA-TF (0x04)

Commands and datasets, in pieces. PS3.8 9.3.5, table 9-22.

| Offset | Size | Field    | Value                                                             | Another value          |
| ------ | ---- | -------- | ----------------------------------------------------------------- | ---------------------- |
| 0      | 1    | Type     | `0x04`                                                            | another PDU            |
| 1      | 1    | Reserved | 0                                                                 | ignore                 |
| 2      | 4    | Length   | at least 6, and at most the [maximum length](#the-maximum-length) | invalid                |
| 6      | rest | PDVs     | one or more, one after the other                                  | none at all is invalid |

### PDV

One piece of a command or dataset. It has no type, only a length. PS3.8 9.3.5.1, table
9-23, and E.2.

| Offset | Size | Field                   | Value                                                                                  | Another value         |
| ------ | ---- | ----------------------- | -------------------------------------------------------------------------------------- | --------------------- |
| 0      | 4    | Length                  | at least 2                                                                             | invalid               |
| 4      | 1    | Presentation context ID | one that was accepted                                                                  | abort, DIMSE-PDU-036  |
| 5      | 1    | Control header          | bit 0: 1 for a command, 0 for a dataset. Bit 1: 1 for the last piece. The others are 0 | ignore the other bits |
| 6      | rest | Data                    | the piece                                                                              |                       |

So the control header is 1 or 3 for a command, and 0 or 2 for a dataset.

### A-RELEASE-RQ (0x05)

"I'm done." PS3.8 9.3.6, table 9-24.

| Offset | Size | Field    | Value  | Another value |
| ------ | ---- | -------- | ------ | ------------- |
| 0      | 1    | Type     | `0x05` | another PDU   |
| 1      | 1    | Reserved | 0      | ignore        |
| 2      | 4    | Length   | 4      | ignore        |
| 6      | rest | Reserved | 4 times 0 | ignore     |

### A-RELEASE-RP (0x06)

"So am I." PS3.8 9.3.7, table 9-25.

| Offset | Size | Field    | Value  | Another value |
| ------ | ---- | -------- | ------ | ------------- |
| 0      | 1    | Type     | `0x06` | another PDU   |
| 1      | 1    | Reserved | 0      | ignore        |
| 2      | 4    | Length   | 4      | ignore        |
| 6      | rest | Reserved | 4 times 0 | ignore     |

### A-ABORT (0x07)

"Something is wrong, I'm gone." PS3.8 9.3.8, table 9-26.

| Offset | Size | Field    | Value                                | Another value                                               |
| ------ | ---- | -------- | ------------------------------------ | ----------------------------------------------------------- |
| 0      | 1    | Type     | `0x07`                               | another PDU                                                 |
| 1      | 1    | Reserved | 0                                    | ignore                                                      |
| 2      | 4    | Length   | 4                                    | invalid                                                     |
| 6      | 1    | Reserved | 0                                    | ignore                                                      |
| 7      | 1    | Reserved | 0                                    | ignore                                                      |
| 8      | 1    | Source   | 0 service user, 2 service provider   | treat as 2, keep the number for the error                   |
| 9      | 1    | Reason   | 0 if the source is 0, else see below | keep the number for the error. Ignore it if the source is 0 |

| Reason | Meaning                 | When Damsel sends it (proposed)                                 |
| ------ | ----------------------- | --------------------------------------------------------------- |
| 0      | not specified           | an error inside Damsel, a timeout, or a stop                    |
| 1      | unrecognized PDU        | the type is none of the seven                                   |
| 2      | unexpected PDU          | a good PDU that the state doesn't allow                         |
| 4      | unrecognized parameter  | never: unknown items are skipped                                |
| 5      | unexpected parameter    | a required item is missing, or there twice and not the same     |
| 6      | invalid parameter value | a wrong length or value, or a P-DATA-TF over the maximum length |

Reason 3 and source 1 are reserved.

## Items

An item is a type, a reserved byte, a 2-byte length and contents. PS3.8 9.3.2 and 9.3.3,
and PS3.7 D.3.3 for the sub-items of user information.

| Type   | Item                                                                   | In the RQ                | In the AC                   |
| ------ | ---------------------------------------------------------------------- | ------------------------ | --------------------------- |
| `0x10` | [Application context](#application-context-0x10)                       | 1                        | 1                           |
| `0x20` | [Presentation context, offered](#presentation-context-offered-0x20)    | 1 to 128                 | never                       |
| `0x21` | [Presentation context, answered](#presentation-context-answered-0x21)  | never                    | one for each in the RQ      |
| `0x30` | [Abstract syntax](#abstract-syntax-0x30)                               | 1 in each `0x20`         | never                       |
| `0x40` | [Transfer syntax](#transfer-syntax-0x40)                               | 1 or more in each `0x20` | 1 in each `0x21`            |
| `0x50` | [User information](#user-information-0x50)                             | 1                        | 1                           |
| `0x51` | [Maximum length](#maximum-length-0x51)                                 | 1                        | 1                           |
| `0x52` | [Implementation class UID](#implementation-class-uid-0x52)             | 1                        | 1                           |
| `0x53` | [Asynchronous operations window](#asynchronous-operations-window-0x53) | 0 or 1                   | 0 or 1, if it was offered   |
| `0x54` | [Role selection](#role-selection-0x54)                                 | up to 1 per SOP class    | for those offered           |
| `0x55` | [Implementation version name](#implementation-version-name-0x55)       | 0 or 1                   | 0 or 1                      |
| `0x56` | [Extended negotiation](#extended-negotiation-0x56)                     | up to 1 per SOP class    | for those offered           |
| `0x57` | [Common extended negotiation](#common-extended-negotiation-0x57)       | up to 1 per SOP class    | never                       |
| `0x58` | [User identity, asked](#user-identity-asked-0x58)                      | 0 or 1                   | never                       |
| `0x59` | [User identity, answered](#user-identity-answered-0x59)                | never                    | 0 or 1, if it was asked for |

The numbers are those of the standard, and what Damsel sends. What it does if an item is missing or
comes twice is in the [rules](#rules-for-all-pdus), and what it does with the contents in
[Negotiation](negotiation.md).

### Application context (0x10)

PS3.8 9.3.2.1, table 9-12.

| Offset | Size | Field    | Value                   | Another value                                 |
| ------ | ---- | -------- | ----------------------- | --------------------------------------------- |
| 0      | 1    | Type     | `0x10`                  | another item                                  |
| 1      | 1    | Reserved | 0                       | ignore                                        |
| 2      | 2    | Length   | up to 64                | treat as an unknown name                      |
| 4      | rest | Name     | `1.2.840.10008.3.1.1.1` | [reject](negotiation.md#when-to-reject) |

### Presentation context, offered (0x20)

PS3.8 9.3.2.2, table 9-13.

| Offset | Size | Field                   | Value                                           | Another value             |
| ------ | ---- | ----------------------- | ----------------------------------------------- | ------------------------- |
| 0      | 1    | Type                    | `0x20`                                          | another item              |
| 1      | 1    | Reserved                | 0                                               | ignore                    |
| 2      | 2    | Length                  | depends on the sub-items                        | invalid                   |
| 4      | 1    | Presentation context ID | odd, 1 to 255, different for each               | invalid, or DIMSE-PDU-038 |
| 5      | 1    | Reserved                | 0                                               | ignore                    |
| 6      | 1    | Reserved                | 0                                               | ignore                    |
| 7      | 1    | Reserved                | 0                                               | ignore                    |
| 8      | rest | Items                   | one abstract syntax, then the transfer syntaxes | without an abstract syntax, DIMSE-PDU-041. Without a transfer syntax, DIMSE-PDU-042 |

### Presentation context, answered (0x21)

It doesn't repeat the abstract syntax: the ID says which offer it answers. PS3.8 9.3.3.2,
table 9-18.

| Offset | Size | Field | Value | Another value |
| --- | --- | --- | --- | --- |
| 0 | 1 | Type | `0x21` | another item |
| 1 | 1 | Reserved | 0 | ignore |
| 2 | 2 | Length | depends on the sub-item | invalid |
| 4 | 1 | Presentation context ID | one that was offered | invalid |
| 5 | 1 | Reserved | 0 | ignore |
| 6 | 1 | Result | 0 accepted, 1 refused by the user, 2 refused without a reason, 3 abstract syntax not supported, 4 transfer syntaxes not supported | refused |
| 7 | 1 | Reserved | 0 | ignore |
| 8 | rest | Items | one transfer syntax. It means nothing if the result isn't 0 | ignore if refused, else invalid |

### Abstract syntax (0x30)

PS3.8 9.3.2.2.1, table 9-14.

| Offset | Size | Field    | Value              | Another value             |
| ------ | ---- | -------- | ------------------ | ------------------------- |
| 0      | 1    | Type     | `0x30`             | another item              |
| 1      | 1    | Reserved | 0                  | ignore                    |
| 2      | 2    | Length   | up to 64           | treat as unsupported      |
| 4      | rest | Name     | UID of a SOP class | refuse the context with 3 |

### Transfer syntax (0x40)

PS3.8 9.3.2.2.2 and 9.3.3.2.1, tables 9-15 and 9-19.

| Offset | Size | Field    | Value                    | Another value        |
| ------ | ---- | -------- | ------------------------ | -------------------- |
| 0      | 1    | Type     | `0x40`                   | another item         |
| 1      | 1    | Reserved | 0                        | ignore               |
| 2      | 2    | Length   | up to 64                 | treat as unsupported |
| 4      | rest | Name     | UID of a transfer syntax | pass over it         |

### User information (0x50)

PS3.8 9.3.2.3 and 9.3.3.3, tables 9-16 and 9-20.

| Offset | Size | Field    | Value                          | Another value |
| ------ | ---- | -------- | ------------------------------ | ------------- |
| 0      | 1    | Type     | `0x50`                         | another item  |
| 1      | 1    | Reserved | 0                              | ignore        |
| 2      | 2    | Length   | depends on the sub-items       | invalid       |
| 4      | rest | Items    | the sub-items `0x51` to `0x59` |               |

### Maximum length (0x51)

PS3.8 D.1, tables D.1-1 and D.1-2.

| Offset | Size | Field          | Value                            | Another value |
| ------ | ---- | -------------- | -------------------------------- | ------------- |
| 0      | 1    | Type           | `0x51`                           | another item  |
| 1      | 1    | Reserved       | 0                                | ignore        |
| 2      | 2    | Length         | 4                                | DIMSE-PDU-020 |
| 4      | 4    | Maximum length | see [below](#the-maximum-length) |               |

### Implementation class UID (0x52)

Which software this is. PS3.7 D.3.3.2, tables D.3-1 and D.3-2.

| Offset | Size | Field                    | Value    | Another value |
| ------ | ---- | ------------------------ | -------- | ------------- |
| 0      | 1    | Type                     | `0x52`   | another item  |
| 1      | 1    | Reserved                 | 0        | ignore        |
| 2      | 2    | Length                   | up to 64 | ignore        |
| 4      | rest | Implementation class UID | any UID  | ignore        |

### Asynchronous operations window (0x53)

How many requests may be open at once. 0 means no limit. PS3.7 D.3.3.3, tables D.3-7 and
D.3-8.

| Offset | Size | Field          | Value                            | Another value |
| ------ | ---- | -------------- | -------------------------------- | ------------- |
| 0      | 1    | Type           | `0x53`                           | another item  |
| 1      | 1    | Reserved       | 0                                | ignore        |
| 2      | 2    | Length         | 4                                | ignore        |
| 4      | 2    | Most invoked   | what the requester may have open | ignore        |
| 6      | 2    | Most performed | what the acceptor may have open  | ignore        |

### Role selection (0x54)

Whether the requester wants to be SCU, SCP or both for a SOP class. In the answer, 1
agrees to a role and 0 turns it down. PS3.7 D.3.3.4, tables D.3-9 and D.3-10.

| Offset | Size       | Field         | Value                        | Another value |
| ------ | ---------- | ------------- | ---------------------------- | ------------- |
| 0      | 1          | Type          | `0x54`                       | another item  |
| 1      | 1          | Reserved      | 0                            | ignore        |
| 2      | 2          | Length        | UID length + 4               | ignore        |
| 4      | 2          | UID length    | up to 64                     | ignore        |
| 6      | UID length | SOP class UID | one of the abstract syntaxes | ignore        |
|        | 1          | SCU role      | 0 or 1                       | ignore        |
|        | 1          | SCP role      | 0 or 1                       | ignore        |

### Implementation version name (0x55)

PS3.7 D.3.3.2, tables D.3-3 and D.3-4.

| Offset | Size | Field    | Value   | Another value |
| ------ | ---- | -------- | ------- | ------------- |
| 0      | 1    | Type     | `0x55`  | another item  |
| 1      | 1    | Reserved | 0       | ignore        |
| 2      | 2    | Length   | 1 to 16 | ignore        |
| 4      | rest | Name     | ASCII   | ignore        |

### Extended negotiation (0x56)

Options of one SOP class, such as fuzzy name search. PS3.7 D.3.3.5, table D.3-11. What
the bytes mean is in PS3.4 B.3.1 for storing, and C.5 for searching and moving.

| Offset | Size       | Field         | Value                                | Another value |
| ------ | ---------- | ------------- | ------------------------------------ | ------------- |
| 0      | 1          | Type          | `0x56`                               | another item  |
| 1      | 1          | Reserved      | 0                                    | ignore        |
| 2      | 2          | Length        | UID length + 2 + that of the options | ignore        |
| 4      | 2          | UID length    | up to 64                             | ignore        |
| 6      | UID length | SOP class UID | one of the abstract syntaxes         | ignore        |
|        | rest       | Options       | depends on the SOP class             | ignore        |

### Common extended negotiation (0x57)

Says what kind of SOP class this is, so that a PACS can store images of a class that it
doesn't know. PS3.7 D.3.3.6, tables D.3-12 and D.3-13.

| Offset | Size                 | Field                | Value                               | Another value |
| ------ | -------------------- | -------------------- | ----------------------------------- | ------------- |
| 0      | 1                    | Type                 | `0x57`                              | another item  |
| 1      | 1                    | Version              | 0                                   | ignore        |
| 2      | 2                    | Length               | depends on the fields               | ignore        |
| 4      | 2                    | UID length           | up to 64                            | ignore        |
| 6      | UID length           | SOP class UID        | one of the abstract syntaxes        | ignore        |
|        | 2                    | Service class length | up to 64                            | ignore        |
|        | Service class length | Service class UID    | `1.2.840.10008.4.2` for storing     | ignore        |
|        | 2                    | Related length       | 0 if there are none                 | ignore        |
|        | Related length       | Related classes      | for each: a 2-byte length and a UID | ignore        |
|        | rest                 | Reserved             | nothing                             | ignore        |

### User identity, asked (0x58)

PS3.7 D.3.3.7.1, table D.3-14.

| Offset | Size          | Field         | Value                                                                    | Another value |
| ------ | ------------- | ------------- | ------------------------------------------------------------------------ | ------------- |
| 0      | 1             | Type          | `0x58`                                                                   | another item  |
| 1      | 1             | Reserved      | 0                                                                        | ignore        |
| 2      | 2             | Length        | depends on the fields                                                    | ignore        |
| 4      | 1             | Kind          | 1 name, 2 name and password, 3 Kerberos ticket, 4 SAML, 5 JSON Web Token | ignore        |
| 5      | 1             | Answer wanted | 0 or 1                                                                   | ignore        |
| 6      | 2             | First length  |                                                                          | ignore        |
| 8      | First length  | First field   | the name, ticket or token                                                | ignore        |
|        | 2             | Second length | 0 unless the kind is 2                                                   | ignore        |
|        | Second length | Second field  | the password                                                             | ignore        |

### User identity, answered (0x59)

PS3.7 D.3.3.7.2, table D.3-15.

| Offset | Size          | Field         | Value                          | Another value |
| ------ | ------------- | ------------- | ------------------------------ | ------------- |
| 0      | 1             | Type          | `0x59`                         | another item  |
| 1      | 1             | Reserved      | 0                              | ignore        |
| 2      | 2             | Length        | answer length + 2              | ignore        |
| 4      | 2             | Answer length | 0 for kinds 1 and 2            | ignore        |
| 6      | Answer length | Answer        | Kerberos ticket or SAML answer | ignore        |

## The maximum length

Each side says how long the P-DATA-TF PDUs may be that **it receives**. The two numbers
are independent, and nothing is negotiated: each sender keeps to the number of the other.

It counts what the length field of the PDU counts, so without the PDU's first 6 bytes. A
PDV takes another 6 of it: 4 for its length, 1 for the context ID and 1 for the control
header. So with a maximum of 16,384, a PDU is at most 16,390 bytes on the wire, and holds
up to 16,378 bytes of an image.

| ID | Requirement | From |
| --- | --- | --- |
| DIMSE-PDU-016 | The length field of a P-DATA-TF must never be higher than the maximum that the other side announced. | PS3.8 D.1 |
| DIMSE-PDU-017 | A maximum of 0 must be read as "no maximum". | PS3.8 D.1 |
| DIMSE-PDU-018 | Even then, Damsel must keep to its own [limit](choices.md#limits) for what it sends. | Damsel, proposed |
| DIMSE-PDU-019 | A P-DATA-TF that is longer than the maximum we announced must be treated as invalid. | PS3.8 D.1 |
| DIMSE-PDU-020 | If the other side announces no maximum, or its item doesn't have 4 bytes, Damsel must act as if it said 16,384. This is a broken system, and 16,384 is small enough for any. | Damsel, proposed |
| DIMSE-PDU-021 | A maximum of 1 to 7 must be refused: an acceptor rejects, a requester aborts. No PDV with data fits in it. | Damsel, proposed |
| DIMSE-PDU-022 | The maximum must only be applied to P-DATA-TF. The other types have [limits](choices.md#limits) of their own. | PS3.8 D.1 |

## Cutting messages into pieces

A command set or dataset can be longer than one PDU. The sender cuts it anywhere, even in
the middle of a number, and the receiver puts it together again.

| ID | Requirement | From |
| --- | --- | --- |
| DIMSE-PDU-023 | Each PDV must hold a piece of either one command set or one dataset. | PS3.8 E.1 |
| DIMSE-PDU-024 | The last piece of a command set must have bit 1 of the control header set, and so must the last piece of a dataset. No other piece may have it. | PS3.8 E.2 |
| DIMSE-PDU-025 | The pieces must be sent in order, the command set first. Pieces of another message must wait until this one is complete. | PS3.8 E.1 |
| DIMSE-PDU-026 | All pieces of a message must use the same presentation context. | PS3.8 E.1 |
| DIMSE-PDU-027 | A PDV must lie in one PDU. All PDVs in a PDU must be from the same message. | PS3.8 E.1 |
| DIMSE-PDU-028 | Each piece that is sent must have an even number of bytes. So with an odd maximum length, leave one byte unused. | PS3.8 E.1 |
| DIMSE-PDU-029 | A piece with an odd number of bytes must be accepted. | Damsel, proposed |
| DIMSE-PDU-030 | Two pieces of the same kind in one PDU should be sent as one. | PS3.8 E.1 |
| DIMSE-PDU-031 | Two pieces of the same kind in one PDU must be accepted. | PS3.8 E.1 |
| DIMSE-PDU-032 | A PDV without data must not be sent. To know which piece is the last, hold one back until there is more. | PS3.8 E.1 |
| DIMSE-PDU-033 | A PDV without data should be accepted, also as the last piece. | PS3.8 E.1 |
| DIMSE-PDU-034 | Bits 2 to 7 of the control header must be sent as 0, and must not be checked. | PS3.8 E.2 |
| DIMSE-PDU-035 | The reader of a command set or dataset must not expect an element, or even its tag, to lie in one piece. | PS3.8 E.1 |
| DIMSE-PDU-036 | A PDV for a presentation context that was not accepted must end in an abort with source 2 and reason 6. | Damsel, proposed |
| DIMSE-PDU-037 | A piece of a dataset where a command is due, or the other way around, or a change of context in the middle of a message, must end in an abort with source 0. | Damsel, proposed |

## Byte orders

They differ by layer, which is easy to get wrong:

| What                        | Byte order    | Set by                                                                           |
| --------------------------- | ------------- | -------------------------------------------------------------------------------- |
| PDUs, items and PDV headers | big endian    | always (PS3.8 9.3.1)                                                             |
| Command sets                | little endian | always, even if the dataset is different (PS3.7 6.3.1)                           |
| Datasets                    | little endian | the transfer syntax. Only one that was retired in 2006 is big endian (PS3.5 A.3) |
