# Native JSON document fields (development)

JSON is a distinct typed relational value, stored as length-prefixed validated UTF-8
(tag 12, u32 little-endian byte length followed by exact source bytes).
A single JSON value is limited to 1 MiB and 128 nested containers, in addition
to existing bounded record, binding, query, index and result limits.

The parser accepts a complete strict JSON value (objects, arrays, strings,
numbers, booleans and null); rejects trailing content, invalid syntax/control
characters, malformed Unicode escapes, unpaired escaped surrogates, invalid
UTF-8, excessive nesting or bytes. The engine deliberately preserves the
original source, including whitespace, duplicate object keys, exact large-number
lexemes and exponent notation. No float conversion, lossy key normalization,
or duplicate-key deletion. JSON null is a typed JSON value; SQL NULL is not.
Equality, UNIQUE, composite equality index, ORDER BY / DISTINCT and grouping use
exact source bytes, **not semantic structural equality or canonical JSON**.
Range predicates, numeric aggregates and native JSON path functions are not
supported. Raw byte ordering is not semantic JSON ordering. Application logic
should select a stable serialization when exact equality is desired.
JSON path extraction, containment, path indexes and canonical structural
comparison remain future features. Don't interpret stored JSON as SQL or code.

```sql
CREATE TABLE messages(id UNSIGNED PRIMARY KEY, metadata JSON NOT NULL);
INSERT INTO messages VALUES(1,'{"language":"မြန်မာ","sequence":12345678901234567890}');
CREATE INDEX meta_exact ON messages(metadata);
SELECT id FROM messages WHERE metadata='{"language":"မြန်မာ","sequence":12345678901234567890}';
```

Rust callers construct `Value::Json(Json::parse(raw)?)`. C ABI JSON tag 12
carries a borrowed UTF-8 byte pointer + length and is opt-in with
`ATOMDB_JSON_TYPES` (0x1fff); prior masks remain unchanged. Java and Dart
wrapper code exposes `Value.json` / `AtomJson`. Native validation is
authoritative, including for decoded storage and TLS inputs.
An external standard JSON crate was attempted, but the approved public registry
fetch timed out. This bounded grammar parser is independent, no new dependency,
and not intended as a general-purpose semantic JSON API. No custom cryptography.
