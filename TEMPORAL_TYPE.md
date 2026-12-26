# Native temporal types (development checkpoint)

The relational engine supports typed `DATE`, `TIME`, and `TIMESTAMP` in SQL, Rust,
C and the TLS result/parameter protocol. Java/JNI and Dart wrapper source exposes
the same types; see the platform evidence matrix for executed wrapper tests.

* DATE: proleptic Gregorian years 0001–9999, signed days from 1970-01-01,
  four-byte little-endian payload, tag 9.
* TIME: local time-of-day without zone, unsigned microseconds from midnight,
  eight-byte little-endian payload, tag 10. Range 0 through 86,399,999,999.
* TIMESTAMP: signed UTC microseconds from Unix epoch, eight-byte little-endian
  payload, tag 11; UTC date must remain within 0001–9999. Input includes an
  explicit Z or numeric offset ±HH:MM (maximum ±14:00); equivalent instants
  normalize to the same value. Negative epoch values are exact. Unknown offset
  -00:00, leap seconds, ambiguous zone-free input and excess fractional digits
  are rejected. Time and timestamp display omits redundant trailing fractional
  zeroes. Named timezones, DST rules and interval arithmetic are not implemented.

Example:
```sql
CREATE TABLE appointments(id UNSIGNED PRIMARY KEY, day DATE, clock TIME, starts TIMESTAMP);
INSERT INTO appointments VALUES(1,'2026-12-26','13:00:00','2026-12-26T13:00:00+06:30');
CREATE INDEX ix_starts ON appointments(starts);
SELECT id FROM appointments WHERE starts>='2026-12-26T06:00:00Z' AND starts<'2026-12-26T07:00:00Z';
```

Ordered B+ trees support equality and range for these fixed-width values. Signed
date and timestamp keys use sign-bit mapping, preserving chronological ordering
including earlier-than-epoch values. Numeric index range planning intersects
same-column bounds for the supported nonpartial, noncovering path; residual
predicates are still evaluated. Contradictory and NULL comparisons yield no
matching rows. Native UNIQUE, nonunique, compatible partial and covering indexes
and composite equality work under their existing documented limits. DEFAULT,
scalar CHECK, ADD COLUMN, MIN/MAX, GROUP BY, DISTINCT and sorting support typed
values. Temporal SUM/AVG and arithmetic are rejected. 
Old clients cannot receive unknown type tags by default: C ABI capability mask
`ATOMDB_TEMPORAL_TYPES` (0xfff) explicitly enables extended types; previous entry
points retain their previous supported type masks. Older engines reject catalog
types they do not understand. No automatic downgrade or destructive conversion.

Unique numeric bulk build uses the bounded authenticated key/id external sorter,
then packs a sorted B+ tree; duplicate key detection aborts the transaction
rather than publishing a partial index. Covering payloads are fetched from the
stable source snapshot while constructing the index. 
