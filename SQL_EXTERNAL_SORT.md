# Bounded external ORDER BY / DISTINCT (ATOM DB 0.4.0)

Actual embedded single-table ordinary-column SELECT sorting and DISTINCT. Existing id ASC path remains direct and streaming, unless DISTINCT is requested. The new AST is deliberately denied through remote TLS (including EXPLAIN).

```sql
SELECT id, word FROM dictionary ORDER BY word ASC LIMIT 100;
SELECT DISTINCT word FROM dictionary ORDER BY word DESC;
SELECT DISTINCT word, meaning FROM dictionary WHERE word LIKE 'prefix%';
EXPLAIN SELECT DISTINCT word FROM dictionary ORDER BY word DESC;
```

Only one ORDER BY key and it must be a projected column. ASC/DESC, existing single typed WHERE and LIMIT are supported. DISTINCT compares the complete projected value tuple, NULL values group together, real signed zeros equal, finite numeric order, text Unicode/UTF-8 byte order and binary lexicographic order; no locale collation. Sort ties use complete projected tuple then original primary ID for deterministic order; NULL first ASC, last DESC. DISTINCT without order returns deterministic tuple order. Output is streamed after sorting. DISTINCT eliminates adjacent exact tuple duplicates within each sorted run and intermediate merge, reducing duplicate ciphertext writes while preserving final global deduplication. No aggregate DISTINCT, join sorting/DISTINCT, arbitrary expressions, multi-key ORDER BY, aliases, OFFSET, TOP-N optimization or distributed sort.

## Memory and disk

Retained in-memory run state bounded to 4 MiB conservative accounting of row and per-column overhead and value payloads. Individual projected/encoded row maximum 1 MiB, maximum 257 columns. Projection budget checked before cloning values. If input exceeds run budget, sorted runs written into a unique OS temporary directory (Unix creation-time mode 0700, run files 0600; Windows inherits OS temporary-directory ACL, not independently validated). Maximum 4 GiB accounted active temporary run bytes (includes headers, frames, tags and simultaneously resident old/new merges), 4096 initial runs, fan-in 8; additional merge passes replace groups of old runs only after successfully finalizing the authenticated new run; the next read verifies its frames. Hard disk budget exceeded or allocation/IO/authentication error fails the atomic script; no unbounded spill. Memory also includes core cache, bounded raw input row, 8 run-reader heads/64 KiB buffers, output, previous DISTINCT tuple, cipher buffers and temporary vector allocations; this is not a hard total process RAM limit. No need for existing SQL engine.

## Encrypted temporary format and threat scope

Use audited XChaCha20-Poly1305 via existing RustCrypto crate, new OS-RNG 256-bit ephemeral key per spilled query; explicit key buffer zeroized on drop. Random 128-bit identity per run, checked uniqueness within query; nonce = run identity || checked 64-bit frame sequence. AAD binds magic, run ID, sequence, frame kind and plaintext length. Every bounded row encoded in memory and encrypted before writing, with 16-byte tag. Run file contains only magic/identity, public frame kind/length, ciphertext and authentication tag. Authenticated zero-length final frame binds final sequence; trusted expected count and file byte length are retained in process; reader checks final frame and EOF. Reordering/replay across rows or identities, truncation, wrong key, modification and trailing data are rejected. Even after LIMIT reached, remaining spill frames are authenticated before final success. No plaintext staging, no disk persistence of ephemeral keys, and no custom cryptographic primitive. Failure/cancellation invokes RAII cleanup, including partial runs. Process crash may leave orphaned encrypted temp files (metadata/size visible, no key recovery by design); no adversarial process memory or OS swap protection, no secure-delete guarantee, no automatic arbitrary temp-file deletion.

Only encrypted spill data written even when source is plaintext. Results emitted before final script commit event remain provisional; a later spill error rolls back script writes. Existing raw/relational encryption/backup formats unchanged. No full analytical optimizer, production OLAP or cross-platform runtime claims.
