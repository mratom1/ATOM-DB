# Experimental encrypted relational remote access (ATOM DB 0.4.0)

The optional `server` Cargo feature now supports a separate relational TLS 1.3 protocol (`atomdb-rel-v1`); raw protocol behavior remains unchanged. It uses the existing independent Rust storage engine, not an external DB. Build using `cargo build --release --locked --features server`.

## Provision and connect

Create an encrypted relational database with the existing local engine and define its tables first. Supply protected password files containing exact bytes (no newline stripping), optionally a database key file of exactly 32 bytes. Provision a new verifier store:

```sh
atomdb-server users-create-rel users reader readonly public_data reader.password writer writer public_data writer.password admin admin - admin.password
atomdb-server serve-rel data.atomdb db.password users server.pem server.key audit.log 127.0.0.1:7040
atomdb-server client-sql 127.0.0.1:7040 localhost ca.pem reader reader.password query.sql text-file:word.txt
```

Here query.sql contains a single `SELECT * FROM public_data WHERE word = ?`. A CA must actually validate the server certificate and hostname. Password files and private TLS key must have restrictive OS permissions. The CLI deliberately prints explicit result data to stdout; protect/redact captured output. It treats emitted rows as provisional until the statement completes successfully. No public deployment is recommended from this experimental checkpoint.

Roles: readonly=SELECT/EXPLAIN SELECT; writer=readonly plus single INSERT/UPDATE/DELETE; admin=allowed remote statements against all existing tables. Nonadministrator ACLs are explicit comma-separated existing canonical table names, resolved to persistent table IDs at startup. Legacy users with no ACL have no relational table access. Missing or unauthorized table is one generic denial; malformed, multiple statements, dynamic identifiers, remote DDL, transaction commands and joins are rejected. The ACL is applied to the parsed, typed bound AST, not substring matching. Authorization is checked against actual table ID before SQL execution. All tables remain managed by a trusted local operator; account and ACL changes require stopping and reprovisioning the server.

## Wire contract

Every message retains the existing u32 big-endian length-prefixed TLS frame. A SQL request is command 16, with little-endian numeric fields, row limit u32, result byte limit u32, SQL byte length u32, parameter count u16, UTF-8 SQL bytes and typed values. Typed value tags are defined in src/remote_sql.rs. Supported values include null, signed/unsigned 64-bit integers, finite f64, Boolean, UTF-8 text and binary blobs. Maximum SQL 1 MiB, 1024 parameters, maximum wire value 16 MiB. Request length is also checked against configured frame limit.

Events use status 8 with event payload (kind, affected u64, count u16, typed fields). Column/row/affected events are provisional; final status zero confirms successful statement resolution. Status 9 indicates a server result budget stop; local client callback cancellation returns status 10 and closes the transport. No server commit event is emitted before resolution. Result row and byte budgets are checked independently on both sides; defaults are 1000 rows and 4 MiB; server hard maximum 10000 rows and 16 MiB. On mutation, exceeding a budget before commit rolls back. A disconnect after commit but before final acknowledgement may leave the outcome uncertain: do not blindly retry. The synchronous scanner may evaluate rows without sending events; cancellation and deadline are checked at output/IO boundaries, not arbitrary CPU instructions. One core row may require the existing bounded core allocation. No claim of general query cancellation or hard execution-memory quota.

All SQL execution across remote clients is serialized by the existing shared relational database lock. No connection pooling, parallel query worker, remote multi-statement transaction, distributed server, TLS runtime platform parity, live ACL administration or full SQL feature coverage is claimed. Existing bounded raw TLS authentication, rate limits, connection and audit controls also apply. Audit records contain generic operation/identity/status, not SQL or values.
