---
last_updated: 2027-01-02
---

# Where Damsel differs from DICOM

Damsel follows the DICOM standard, except for what is listed here. Ask before adding
to it, and say why.

## A search leaves out what has no value

C-FIND isn't built yet. When it is, a search for Study ID 2 returns only the studies
whose Study ID is 2, and not those that have none. The same goes for every other
attribute.

[PS3.4, C.2.2.1.2](https://dicom.nema.org/medical/dicom/current/output/chtml/part04/sect_C.2.2.html)
says to return both: an empty value is unknown, so it might be a 2. We don't, because:

- Who searches for 2 doesn't want every study without an ID in each answer.
- dcm4chee, Orthanc and dcmqrscp leave them out too, as our harness saw with Study ID.
  So that is what other systems are used to.
- Nothing is lost. The same study is still found by its UID, or by anything else that
  it has a value for.

The price is that a search by, say, birth date misses a patient whose birth date was
never filled in, and doesn't tell.

A search that leaves the attribute empty, or asks for `*`, matches everything, so it
does return them.

In the harness, this is `unknown_matches` in [pacs.rs](../../tests/e2e/src/pacs.rs).
