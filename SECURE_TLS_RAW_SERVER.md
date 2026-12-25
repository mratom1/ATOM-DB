# ATOM DB secure raw TLS server (experimental 0.4.0)

Optional independent raw embedded engine server, not another database
wrapper. Feature "server" must be explicitly enabled; default embedded
crate does not compile/link TLS dependencies or server binary. No storage
format/product version change. This milestone is actual local network TLS
and role enforcement, not a full relational SQL server, distributed
database, production deployment, or high-scale benchmark.

## Build and local usage

    cargo build --release --locked --features server --bin atomdb-server --bin atomdb

Pinned Rustls 0.23.49, rustls-pemfile 2.2.0, locked ring 0.17.14 and
rustls-webpki 0.103.17; compiled classical ring provider with TLS 1.3 only.
No post-quantum claim (ring provider explicitly classical). Existing
Argon2id crate handles application password verification; no homegrown
crypto. Certificate and private key supplied by authorized operator;
no production private key embedded. Unix TLS key must not be group/world
accessible. Client uses supplied trusted CA roots and verified hostname
or IP, no insecure certificate bypass. ALPN atomdb-raw-v1 required.

Create an encrypted raw DB using existing CLI (exact password-file bytes,
optionally ATOMENC2):
    atomdb --encrypted STORAGE_PW_FILE create STORE.atomdb
    atomdb-server users-create NEW_USERS_FILE admin admin ADMIN_PW_FILE reader readonly READER_PW_FILE writer writer WRITER_PW_FILE

Each user record is a username, one role and password file. Use unique
strong secrets at least 12 bytes (max 1024), separate DB storage password
and user passwords. Users file private 0600 on Unix, fixed Argon2id PHC
salted hashes only, no plaintext. Existing file never overwritten.
No live account management/reload or external identity provider yet.

Run actual server with certificate chain PEM + matching private key PEM
provided by operator:
    atomdb-server serve STORE.atomdb STORAGE_PW_FILE USERS_FILE TLS_CERT_PEM TLS_KEY_PEM NEW_AUDIT_FILE [LISTEN_ADDR] [--db-key-file KEY_FILE] [--allow-remote]

Default address 127.0.0.1:7040, non-loopback bind explicitly opt-in.
No public endpoint automatically enabled or deployed. Key file must be
exactly 32 bytes if used. Explicit LAN/public deployment requires operator
network/firewall/cert management and additional review; this is not
production-ready. Audit path must be NEW per process launch so no
arbitrary existing files (including DB or aliases) can be modified.
Archive previous audit segments separately; no automatic deletion.

Verified Rust remote client API atomdb::server::Client and real CLI:
    atomdb-server client-get ADDR HOSTNAME CA_FILE USER PASSWORD_FILE KEY
    atomdb-server client-put ADDR HOSTNAME CA_FILE USER PASSWORD_FILE KEY VALUE_FILE
    atomdb-server client-delete ADDR HOSTNAME CA_FILE USER PASSWORD_FILE KEY
    atomdb-server client-check ADDR HOSTNAME CA_FILE USER PASSWORD_FILE

GET prints exact bytes as hex, PUT uses a value file (no inline secret in
args), CHECK administrator only. CLI password file paths only; caller
wipes their own secret buffers when appropriate. Client does not retry
mutations automatically; if connection fails after possible commit,
inspect state before retrying.

## Auth and role policy

- User store ATOMDB-AUTH1 text header then tab-separated username, role,
  PHC verifier. Up to 1024 users and 1MiB bounded file; username ASCII
  alphanumeric first, then alnum/_/./- up to 64 bytes.
- Exactly Argon2id v19, memory 65536 KiB, time 3, parallelism 1, 16-byte salt,
  32-byte digest. Reject malformed/unbounded PHC parameters, group/world
  accessible auth store (Unix) and wrong role/duplicate username. Unknown
  usernames run dummy verifier at same fixed KDF cost, generic auth failure.
- No database operation before application-layer auth over TLS.
- readonly: GET and QUIT; writer: GET, PUT, DELETE and QUIT; admin: all
  raw operations including CHECK. Unauthorized command denied without
  executing; no anonymous read or write. Database-level roles only, no
  relational tables/SQL/general RBAC engine.
- Per-IP initial auth attempts (including malformed initial commands) fixed
  60-second window, default five attempts. Successful attempts count too,
  to bound reconnect/KDF costs. Rate state bounded 4096 peers, expired
  state removed on next attempt, unknown peers rejected when table full.
  Socket auth/connection limits provide additional bound. Oversized frames
  rejected before allocating or KDF.
- Audit per auth and operation: timestamp, peer IP, validated username or
  "-", operation name, static status. No passwords, values, record IDs,
  SQL payload or TLS key material logged. Mutation "intent" synced before
  operation, outcome synced afterward; if post-commit audit fails, close
  without success reply (client outcome uncertain). New audit segments
  with default 16 MiB cap; if full/unavailable fail closed, require new
  segment by controlled restart. Unix private permissions, other platform
  ACL configuration not verified.

## Framed wire protocol (inside authenticated TLS stream)

Each request and response has u32 big-endian body length, nonzero and
bounded; no plaintext TCP protocol. Request first u8 command:
- 1 AUTH: u8 username byte length (1..64), exact ASCII username bytes,
  followed by 1..1024 password bytes. First request only.
- 2 GET: u64 little-endian key.
- 3 PUT: u64 little-endian key then raw value bytes (may be empty).
- 4 DELETE: u64 key.
- 5 CHECK: no payload, admin only.
- 6 QUIT: no payload, closes connection after reply.
- Unknown/invalid shape rejected, auth required before DB commands.
Replies first u8 status: 0 OK, 1 NOT_FOUND, 2 INVALID, 3 AUTH_REQUIRED
(including bad credentials), 4 DENIED, 5 RATE_LIMITED, 6 BUSY, 7 SERVER_ERROR.
GET OK payload exact raw bytes, CHECK OK payload u64 row count, other
successful replies empty. Request key supports all 64 unsigned bits.

## Bounded resource and security behavior

Default eight active connection threads (configurable 1..32), default
two concurrent Argon2 authentications (1..4, each 64 MiB KDF), no unbounded
accept queue or worker list beyond OS listener backlog; extra sockets
closed before TLS. Default value cap 1MiB, configurable max16MiB with
connections × value cap <=128MiB. Pre-auth frame cap 1090 bytes, post-auth
value cap +9; lengths validated before allocation. Raw GET checks encoded
value length before allocating overflow data. Core also has existing
bounded cache/page/value limits. TLS buffers limited to 64KiB. Absolute
network-phase deadline (default 5s, configurable 100ms..60s) across
handshake/frame read and write, not just per-syscall timeout; slow drip
cannot hold one frame forever. Session idle timeout/stop and disconnect
release connection slot; ongoing fixed KDF or DB operation may finish.
No asynchronous cancellation or CPU deadline for long admin integrity
check. No unbounded returned record collection.

SharedDb single exclusive encrypted backing, serialized durable writes,
logical concurrent callers/read snapshots, physical I/O mutex. Existing
storage commit and lock semantics preserved. No plaintext staging.
No connection pool, network transaction/session snapshot, streaming
range rows, SQL/parser remote statement surface, relational table ACL,
account CRUD, TLS certificate renewal service, public load/DDoS protection,
multi-node replication or distributed transactions in this slice.
No guarantee against native process compromise, untrusted filesystem/
operator, external credential theft or audit directory tampering.
Windows/Android/macOS/iOS server runtime not verified at this checkpoint.
See SECURE_TLS_RAW_SERVER_TEST_REPORT.md.
