---
last_updated: 2027-01-02
---

# DIMSE: examples

Real messages, byte by byte, to test a parser and a writer against. Part of the
[DICOM network protocol](dimse.md). What the bytes mean in general is in
[PDUs](dimse-pdus.md) and [Messages](dimse-messages.md).

They were recorded between two tools of DCMTK 3.7.0. The first six are one whole
connection, in this order: `echoscu` as `SCANNER` asks `storescp` as `ARCHIVE` whether it
is there.

A writer that encodes the same values should give the same bytes, with one exception:
DCMTK sends `ff` in byte 105 of the request, which is reserved and should be 0.

## A-ASSOCIATE-RQ

`SCANNER` asks `ARCHIVE` for the Verification SOP class.

```text
0100000000cd00010000415243484956452020202020202020205343414e4e45
5220202020202020202000000000000000000000000000000000000000000000
0000000000000000000010000015312e322e3834302e31303030382e332e312e
312e312000002e0100ff0030000011312e322e3834302e31303030382e312e31
40000011312e322e3834302e31303030382e312e325000003a51000004000040
005200001b312e322e3237362e302e373233303031302e332e302e332e372e30
5500000f4f464649535f44434d544b5f333730
```

| Offset | Bytes                                               | Meaning                                                           |
| ------ | --------------------------------------------------- | ----------------------------------------------------------------- |
| 0      | `01 00 00 00 00 cd`                                 | **A-ASSOCIATE-RQ**, 205 bytes follow                              |
| 6      | `00 01`                                             | Protocol version: 1                                               |
| 8      | `00 00`                                             | reserved                                                          |
| 10     | `41 52 43 48 49 56 45 20 20 20 20 20 20 20 20 20`   | Called AE title: `ARCHIVE`, with 9 spaces                         |
| 26     | `53 43 41 4e 4e 45 52 20 20 20 20 20 20 20 20 20`   | Calling AE title: `SCANNER`, with 9 spaces                        |
| 42     | `00`, 32 times                                      | reserved                                                          |
| 74     | `10 00 00 15`                                       | **Item: application context**, 21 bytes follow                    |
| 78     | `31 2e 32 2e 38 34 30 2e 31 30 30 30 38 2e 33 2e …` | Name: `1.2.840.10008.3.1.1.1`, the only DICOM application context |
| 99     | `20 00 00 2e`                                       | **Item: presentation context, offered**, 46 bytes follow          |
| 103    | `01`                                                | Presentation context ID: 1                                        |
| 104    | `00 ff 00`                                          | reserved                                                          |
| 107    | `30 00 00 11`                                       | **Item: abstract syntax**, 17 bytes follow                        |
| 111    | `31 2e 32 2e 38 34 30 2e 31 30 30 30 38 2e 31 2e …` | Name: `1.2.840.10008.1.1`, Verification                           |
| 128    | `40 00 00 11`                                       | **Item: transfer syntax**, 17 bytes follow                        |
| 132    | `31 2e 32 2e 38 34 30 2e 31 30 30 30 38 2e 31 2e …` | Name: `1.2.840.10008.1.2`, Implicit VR Little Endian              |
| 149    | `50 00 00 3a`                                       | **Item: user information**, 58 bytes follow                       |
| 153    | `51 00 00 04`                                       | **Item: maximum length**, 4 bytes follow                          |
| 157    | `00 00 40 00`                                       | Maximum length: 16,384                                            |
| 161    | `52 00 00 1b`                                       | **Item: implementation class UID**, 27 bytes follow               |
| 165    | `31 2e 32 2e 32 37 36 2e 30 2e 37 32 33 30 30 31 …` | Implementation class UID: `1.2.276.0.7230010.3.0.3.7.0`           |
| 192    | `55 00 00 0f`                                       | **Item: implementation version name**, 15 bytes follow            |
| 196    | `4f 46 46 49 53 5f 44 43 4d 54 4b 5f 33 37 30`      | Name: `OFFIS_DCMTK_370`                                           |

## A-ASSOCIATE-AC

`ARCHIVE` accepts. Bytes 10 to 73 are those of the request.

```text
0200000000b800010000415243484956452020202020202020205343414e4e45
5220202020202020202000000000000000000000000000000000000000000000
0000000000000000000010000015312e322e3834302e31303030382e332e312e
312e31210000190100000040000011312e322e3834302e31303030382e312e32
5000003a51000004000040005200001b312e322e3237362e302e373233303031
302e332e302e332e372e305500000f4f464649535f44434d544b5f333730
```

| Offset | Bytes                                               | Meaning                                                           |
| ------ | --------------------------------------------------- | ----------------------------------------------------------------- |
| 0      | `02 00 00 00 00 b8`                                 | **A-ASSOCIATE-AC**, 184 bytes follow                              |
| 6      | `00 01`                                             | Protocol version: 1                                               |
| 8      | `00 00`                                             | reserved                                                          |
| 10     | `41 52 43 48 49 56 45 20 20 20 20 20 20 20 20 20`   | reserved, copied from the request                                 |
| 26     | `53 43 41 4e 4e 45 52 20 20 20 20 20 20 20 20 20`   | reserved, copied from the request                                 |
| 42     | `00`, 32 times                                      | reserved                                                          |
| 74     | `10 00 00 15`                                       | **Item: application context**, 21 bytes follow                    |
| 78     | `31 2e 32 2e 38 34 30 2e 31 30 30 30 38 2e 33 2e …` | Name: `1.2.840.10008.3.1.1.1`, the only DICOM application context |
| 99     | `21 00 00 19`                                       | **Item: presentation context, answered**, 25 bytes follow         |
| 103    | `01`                                                | Presentation context ID: 1                                        |
| 104    | `00`                                                | reserved                                                          |
| 105    | `00`                                                | Result: accepted                                                  |
| 106    | `00`                                                | reserved                                                          |
| 107    | `40 00 00 11`                                       | **Item: transfer syntax**, 17 bytes follow                        |
| 111    | `31 2e 32 2e 38 34 30 2e 31 30 30 30 38 2e 31 2e …` | Name: `1.2.840.10008.1.2`, Implicit VR Little Endian              |
| 128    | `50 00 00 3a`                                       | **Item: user information**, 58 bytes follow                       |
| 132    | `51 00 00 04`                                       | **Item: maximum length**, 4 bytes follow                          |
| 136    | `00 00 40 00`                                       | Maximum length: 16,384                                            |
| 140    | `52 00 00 1b`                                       | **Item: implementation class UID**, 27 bytes follow               |
| 144    | `31 2e 32 2e 32 37 36 2e 30 2e 37 32 33 30 30 31 …` | Implementation class UID: `1.2.276.0.7230010.3.0.3.7.0`           |
| 171    | `55 00 00 0f`                                       | **Item: implementation version name**, 15 bytes follow            |
| 175    | `4f 46 46 49 53 5f 44 43 4d 54 4b 5f 33 37 30`      | Name: `OFFIS_DCMTK_370`                                           |

## C-ECHO-RQ

A P-DATA-TF with one PDV, which holds the whole command set.

```text
04000000004a0000004601030000000004000000380000000000020012000000
312e322e3834302e31303030382e312e31000000000102000000300000001001
02000000010000000008020000000101
```

| Offset | Bytes                                               | Meaning                                                                                           |
| ------ | --------------------------------------------------- | ------------------------------------------------------------------------------------------------- |
| 0      | `04 00 00 00 00 4a`                                 | **P-DATA-TF**, 74 bytes follow                                                                    |
| 6      | `00 00 00 46`                                       | **PDV**, 70 bytes follow                                                                          |
| 10     | `01`                                                | Presentation context ID: 1                                                                        |
| 11     | `03`                                                | Control header: a command, and its last piece                                                     |
| 12     | `00 00 00 00 04 00 00 00 38 00 00 00`               | (0000,0000) Group Length: 56 bytes after this element                                             |
| 24     | `00 00 02 00 12 00 00 00 31 2e 32 2e 38 34 30 2e …` | (0000,0002) Affected SOP Class UID: `1.2.840.10008.1.1`, Verification, with a NUL to make it even |
| 50     | `00 00 00 01 02 00 00 00 30 00`                     | (0000,0100) Command Field: `0x0030`, C-ECHO request                                               |
| 60     | `00 00 10 01 02 00 00 00 01 00`                     | (0000,0110) Message ID: 1                                                                         |
| 70     | `00 00 00 08 02 00 00 00 01 01`                     | (0000,0800) Command Data Set Type: `0x0101`, no dataset                                           |

## C-ECHO-RSP

Success.

```text
0400000000540000005001030000000004000000420000000000020012000000
312e322e3834302e31303030382e312e31000000000102000000308000002001
0200000001000000000802000000010100000009020000000000
```

| Offset | Bytes                                               | Meaning                                                                                           |
| ------ | --------------------------------------------------- | ------------------------------------------------------------------------------------------------- |
| 0      | `04 00 00 00 00 54`                                 | **P-DATA-TF**, 84 bytes follow                                                                    |
| 6      | `00 00 00 50`                                       | **PDV**, 80 bytes follow                                                                          |
| 10     | `01`                                                | Presentation context ID: 1                                                                        |
| 11     | `03`                                                | Control header: a command, and its last piece                                                     |
| 12     | `00 00 00 00 04 00 00 00 42 00 00 00`               | (0000,0000) Group Length: 66 bytes after this element                                             |
| 24     | `00 00 02 00 12 00 00 00 31 2e 32 2e 38 34 30 2e …` | (0000,0002) Affected SOP Class UID: `1.2.840.10008.1.1`, Verification, with a NUL to make it even |
| 50     | `00 00 00 01 02 00 00 00 30 80`                     | (0000,0100) Command Field: `0x8030`, C-ECHO answer                                                |
| 60     | `00 00 20 01 02 00 00 00 01 00`                     | (0000,0120) Message ID Being Responded To: 1                                                      |
| 70     | `00 00 00 08 02 00 00 00 01 01`                     | (0000,0800) Command Data Set Type: `0x0101`, no dataset                                           |
| 80     | `00 00 00 09 02 00 00 00 00 00`                     | (0000,0900) Status: 0000, success                                                                 |

## A-RELEASE-RQ

From `SCANNER`.

```text
05000000000400000000
```

| Offset | Bytes               | Meaning                          |
| ------ | ------------------- | -------------------------------- |
| 0      | `05 00 00 00 00 04` | **A-RELEASE-RQ**, 4 bytes follow |
| 6      | `00 00 00 00`       | reserved                         |

## A-RELEASE-RP

From `ARCHIVE`. Then `SCANNER` closes the connection.

```text
06000000000400000000
```

| Offset | Bytes               | Meaning                          |
| ------ | ------------------- | -------------------------------- |
| 0      | `06 00 00 00 00 04` | **A-RELEASE-RP**, 4 bytes follow |
| 6      | `00 00 00 00`       | reserved                         |

## A-ASSOCIATE-RJ

From another connection, where the called AE title was wrong.

```text
03000000000400010107
```

| Offset | Bytes               | Meaning                                |
| ------ | ------------------- | -------------------------------------- |
| 0      | `03 00 00 00 00 04` | **A-ASSOCIATE-RJ**, 4 bytes follow     |
| 6      | `00`                | reserved                               |
| 7      | `01`                | Result: permanent                      |
| 8      | `01`                | Source: service user                   |
| 9      | `07`                | Reason: called AE title not recognized |

## A-ABORT

From another connection, where the requester gave up.

```text
07000000000400000000
```

| Offset | Bytes               | Meaning                     |
| ------ | ------------------- | --------------------------- |
| 0      | `07 00 00 00 00 04` | **A-ABORT**, 4 bytes follow |
| 6      | `00 00`             | reserved                    |
| 8      | `00`                | Source: service user        |
| 9      | `00`                | Reason: none                |
