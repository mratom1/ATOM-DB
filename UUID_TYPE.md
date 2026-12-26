# Native UUID data type (development)

UUID is a distinct fixed 128-bit type (catalog type tag 7). An ATROW002 non-null UUID value stores exactly 16 bytes in network/text order; NULL uses the existing nullable marker. Existing scalar tags 1–6 and row/catalog encodings are unchanged. SQL accepts a quoted canonical-shape UUID string (8-4-4-4-12 hexadecimal); uppercase is normalized to exact bytes, output is lowercase. No whitespace/braces/non-hex/alternate shape accepted. All 128-bit values including nil and all ones remain representable; no generation, version or cryptographically secure randomness claim. Rust `Value::Uuid([u8;16])`, `parse_uuid` and `format_uuid` are explicit typed operations. Bound UUID parameters must use the UUID type rather than implicit TEXT/BLOB coercion.

Examples:
```sql
CREATE TABLE accounts(id UNSIGNED PRIMARY KEY, external_id UUID NOT NULL);
CREATE UNIQUE INDEX by_external_id ON accounts(external_id);
INSERT INTO accounts VALUES(1,'12345678-9abc-def0-1234-56789abcdef0');
SELECT id FROM accounts WHERE external_id='12345678-9abc-def0-1234-56789abcdef0';
```

UUID equality, NULL, typed DEFAULT and equality CHECK, append-only ADD COLUMN migration and full CRUD supported. Standalone exact unique/nonunique UUID hash index uses single-component typed tuple routing with collision-safe exact row verification. Composite hash supports UUID among ordered components, and existing numeric covering index may include UUID payload; partial numeric index predicates can compare a UUID. All existing tuple tags/hashes preserved; UUID hash tag 7 followed by the 16 bytes. UUID GROUP BY, DISTINCT, ORDER BY, MIN/MAX use byte-lexicographic canonical order; encrypted sort spill uses tag7+fixed16 bytes and bounded memory. UUID range predicates, numeric aggregation SUM/AVG, numeric JOIN keys, text LIKE/MATCH are explicitly rejected. No ordered UUID range index or UUID generation is claimed.

## Transport and backward compatibility
Old database engines reject unknown UUID catalog type tag when reading participating descriptors, not silently treating UUID as a blob. Unchanged legacy tables retain previous encodings. TLS typed query/result frames add tag7 + 16 bytes, with existing strict bounds and existing tags unchanged. Old remote decoders reject unknown tags rather than reinterpret them. Remote DDL still denied.

C ABI struct layout and existing ABI version 1 remain unchanged. Legacy `atomdb_sql` explicitly refuses UUID parameter tags and UUID row results to protect old wrappers, including older JNI implementations which otherwise cannot copy UUID bytes. New additive `atomdb_sql_v2` opts into extended typed values, UUID tag7, exactly 16 bytes in `bytes/len`; callbacks borrow the bytes only during invocation. New C, Dart and JNI/Java SDK source uses explicit v2. Use `AtomUuid` in Dart and `Value.uuid(byte[])` / `asUuid()` in Java; copies and exact lengths validated, not Blob. New wrappers require the new symbol. Do not silently reinterpret unknown types. See [executed results](UUID_TYPE_TEST_REPORT.md) for platform scope.

The subsequent DECIMAL checkpoint introduces capability-mask SQL entrypoint for future extended types; old v2 remains UUID-only. See [DECIMAL_TYPE.md](DECIMAL_TYPE.md).
