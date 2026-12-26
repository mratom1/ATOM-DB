MASTER DEVELOPMENT PROMPT — ATOM DB

1. Project Objective

Design, implement, test, benchmark, and package a production-oriented, high-performance, cross-platform database management system named ATOM DB.

ATOM DB must be an independently implemented database engine, not a graphical wrapper around SQLite, PostgreSQL, MySQL, MongoDB, RocksDB, or another existing database engine.

The system must be designed to efficiently handle datasets containing:

- 100,000 records
- 1 million records
- 10 million records
- 100 million records
- 1 billion records
- Multiple billions of records through partitioning and distributed storage

Prioritize performance, data integrity, security, reliability, scalability, low memory consumption, and developer usability.

Do not claim performance or scalability that has not been verified through reproducible benchmarks.

2. Core Technology

Use the following technology stack:

- Rust for the core database engine.
- Flutter for the database management studio.
- Rust-based networking and database server.
- Native C-compatible ABI for cross-platform SDK integration.
- Dart FFI for Flutter integration.
- JNI bindings for Android.
- Native bindings for Windows, Linux, and macOS.
- WebAssembly-compatible embedded engine where technically feasible.

Use established, audited libraries for cryptography, compression, networking, and operating-system integration where appropriate.

Do not use an existing database engine as the underlying storage system.

3. Database Operating Modes

Support three independent operating modes.

Embedded Mode

- Serverless database.
- Fully offline operation.
- Direct local file access.
- Suitable for mobile and desktop applications.
- Minimal resource consumption.
- No mandatory account or internet connection.

Server Mode

- Dedicated ATOM DB server.
- Multiple concurrent client connections.
- Connection pooling.
- Authentication and authorization.
- Remote query execution.
- TLS-encrypted communication.
- Centralized database management.

Distributed Mode

- Horizontal scaling.
- Multi-node storage.
- Automatic and manual partitioning.
- Sharding.
- Replication.
- Leader election.
- Node health monitoring.
- Failure recovery.
- Controlled rebalancing.
- Explicit consistency guarantees.
- Distributed transaction support where implemented and verified.

Embedded databases must not require distributed infrastructure.

4. Independent Storage Engine

Implement a custom persistent binary storage format using the ".atomdb" extension.

Implement:

- Page-based storage architecture.
- Configurable page sizes.
- Fixed-size and variable-size records.
- Slotted pages.
- Binary serialization.
- Free-space management.
- Page allocation and recycling.
- Overflow pages for large records.
- Large object storage.
- Storage fragmentation management.
- Online and offline compaction.
- Checksums for corruption detection.
- Versioned file headers.
- Backward-compatible format migration.
- Portable database files.
- Streaming import and export.
- Efficient sequential and random access.

Use 64-bit record identifiers, page identifiers, offsets, and counters with checked arithmetic.

Avoid architectural limits that prevent billion-record datasets.

Never load an entire database into memory.

Implement bounded buffer pools and demand-driven page loading.

5. High-Performance Indexing

Implement persistent, disk-aware indexing.

Required index types:

- B+ Tree indexes.
- Hash indexes.
- Unique indexes.
- Composite indexes.
- Secondary indexes.
- Range indexes.
- Full-text inverted indexes.
- Partial indexes.
- Covering indexes.

Support optional vector indexing as a separate extension after the core database is stable.

Implement:

- Efficient index creation.
- Index updates and deletion.
- Bulk index construction.
- Concurrent index access.
- Index integrity validation.
- Index statistics.
- Index rebuilding.
- Query-aware index selection.

Indexed point lookups must avoid unnecessary full-table scans.

6. Query Engine

Implement an independent SQL-compatible query engine.

Initial SQL support:

- CREATE DATABASE
- CREATE TABLE
- ALTER TABLE
- DROP TABLE
- INSERT
- SELECT
- UPDATE
- DELETE
- WHERE
- JOIN
- GROUP BY
- ORDER BY
- HAVING
- LIMIT
- OFFSET
- COUNT
- SUM
- AVG
- MIN
- MAX
- DISTINCT
- CREATE INDEX
- DROP INDEX
- BEGIN
- COMMIT
- ROLLBACK
- EXPLAIN
- EXPLAIN ANALYZE

Implement:

- SQL tokenizer.
- SQL parser.
- Abstract syntax tree.
- Semantic validation.
- Logical query planner.
- Physical query planner.
- Cost-based query optimization.
- Predicate pushdown.
- Projection pruning.
- Index selection.
- Join optimization.
- Prepared statements.
- Parameterized queries.
- Streaming result cursors.
- Query cancellation.
- Query timeouts.
- Execution memory limits.

Support vectorized batch execution for analytical queries where beneficial.

Implement external sorting and disk-spilling operators for queries exceeding available RAM.

Never return an unbounded billion-record result set as a single in-memory collection.

7. Data Models and Types

Support relational tables and JSON document fields.

Implement:

- Integer types.
- Floating-point types.
- Exact decimal types.
- Boolean.
- UTF-8 strings.
- Binary data.
- JSON.
- UUID.
- Date.
- Time.
- Timestamp.
- NULL.
- Large binary objects.

Support:

- Primary keys.
- Foreign keys.
- Unique constraints.
- NOT NULL constraints.
- Default values.
- CHECK constraints.
- Auto-generated identifiers.
- Schema migrations.

Ensure correct Unicode handling, including Myanmar-language text.

8. Transaction and Concurrency Engine

Implement reliable ACID transactions.

Required components:

- Write-Ahead Logging.
- Multi-Version Concurrency Control.
- Transaction isolation.
- Snapshot management.
- Atomic commits.
- Transaction rollback.
- Savepoints.
- Deadlock detection.
- Lock timeout handling.
- Checkpoint management.
- Crash recovery.
- Background cleanup of obsolete record versions.

Support multiple concurrent readers and safe concurrent writers.

Clearly document supported isolation levels and transaction guarantees.

Test interrupted writes, unexpected process termination, power-loss simulations, and partially written storage pages.

Acknowledged durable transactions must survive recovery under the documented storage guarantees.

9. Billion-Record Performance Architecture

Design for datasets significantly larger than available system memory.

Implement:

- Configurable buffer pool.
- Adaptive caching.
- Asynchronous disk I/O where beneficial.
- Batched writes.
- Group commits.
- Bulk loading.
- Sequential write optimization.
- Parallel query execution.
- Multi-core CPU utilization.
- SIMD acceleration where appropriate.
- Partition pruning.
- Data partitioning.
- Horizontal sharding.
- Streaming query execution.
- External merge sorting.
- Background compaction.
- Adaptive query planning.
- Resource-aware task scheduling.
- Backpressure.
- Bounded execution queues.

Use row-oriented storage for transactional workloads.

Evaluate optional columnar storage for analytical workloads without compromising transactional correctness.

Support SSD and NVMe optimization while preserving compatibility with standard storage devices.

Avoid unnecessary memory copies, repeated serialization, and excessive disk seeks.

Optimize actual bottlenecks using profiling rather than assumptions.

10. Memory and Resource Management

ATOM DB must operate on both resource-constrained mobile devices and high-performance servers.

Provide configurable resource profiles:

- Mobile / Low Memory
- Desktop
- Server
- High Performance
- Enterprise Cluster

Allow configuration of:

- Maximum RAM usage.
- Cache size.
- Worker thread count.
- Query execution memory.
- Connection limits.
- Background task limits.
- Temporary disk usage.
- CPU usage preferences.

When memory limits are reached, use disk spilling, backpressure, or controlled query termination instead of uncontrolled memory growth.

Prevent memory leaks, integer overflow, resource exhaustion, and unbounded allocations.

11. Security Architecture

Implement security from the beginning.

Required features:

- AES-256-GCM or another audited authenticated encryption algorithm.
- Encryption at rest.
- Encrypted transaction logs.
- Encrypted backups.
- Argon2id password-based key derivation.
- Secure random key generation.
- Unique encryption nonces.
- Secure key management.
- Optional password protection.
- Optional external key files.
- Key rotation.
- TLS communication.
- Role-based access control.
- Database-level permissions.
- Table-level permissions.
- Read-only access.
- Audit logging.
- Authentication rate limiting.
- SQL injection prevention through parameterized queries.
- Malformed database file protection.

Never implement custom cryptographic primitives.

Never store plaintext passwords or hardcoded production encryption keys.

Document the security threat model and limitations.

12. Backup, Recovery, and Data Integrity

Implement:

- Full backups.
- Incremental backups.
- Consistent online backups.
- Point-in-time recovery.
- Snapshot export.
- Database integrity checking.
- Corruption detection.
- Recovery utilities.
- Transaction log replay.
- Database repair tools.
- Backup verification.
- Restore verification.

Recovery operations must never silently discard data.

Destructive repair operations must require explicit confirmation.

13. Database Management Studio

Create a professional cross-platform application named ATOM DB Studio.

Support Windows, Android, Linux, and macOS.

Required features:

- Create and open databases.
- Connect to remote ATOM DB servers.
- Database explorer.
- Table and schema designer.
- SQL editor with syntax highlighting.
- Query autocomplete.
- Query history.
- Query execution plans.
- Data grid with virtual scrolling.
- Server-side filtering and pagination.
- Record editing.
- Index management.
- Transaction monitoring.
- Database size monitoring.
- CPU and memory monitoring.
- Backup and restore.
- User and permission management.
- Import and export.
- Performance dashboard.
- Database integrity checker.
- Server and cluster management.
- Dark and light themes.
- English and Myanmar language support.

The UI must remain responsive when browsing databases containing millions or billions of records.

Never fetch all records simply to display a table.

Use cursor-based pagination and virtualized rendering.

14. Developer SDK

Develop official SDKs for:

- Rust
- Flutter / Dart
- Android / Kotlin
- Java
- C / C++
- Python
- JavaScript / TypeScript
- C# / .NET
- Go

Provide:

- Embedded database APIs.
- Remote database APIs.
- Prepared statements.
- Asynchronous operations.
- Transaction APIs.
- Streaming query results.
- Bulk insert APIs.
- Connection management.
- Error handling.
- SDK documentation.
- Complete working examples.
- Versioned releases.

SDKs must not require internet access for local database operations.

15. Import and Export

Support:

- CSV
- JSON
- JSON Lines
- SQL dumps
- Apache Parquet
- ATOM DB native format

Provide migration tools for SQLite, MySQL, PostgreSQL, and MongoDB.

External databases may be used by migration utilities and comparative benchmarks, but must never become ATOM DB's underlying storage engine.

Large imports must use streaming and bounded memory.

Include progress reporting, cancellation, and safe recovery from interrupted imports.

16. Performance Benchmarking

Create an independent, reproducible benchmark suite.

Test datasets containing:

- 100,000 records.
- 1,000,000 records.
- 10,000,000 records.
- 100,000,000 records.
- 1,000,000,000 records.

Test multiple record sizes, realistic data distributions, random keys, sequential keys, and mixed read/write workloads.

Measure:

- Bulk insert throughput.
- Single-record insert latency.
- Indexed lookup latency.
- Range query performance.
- Full-table scan throughput.
- Update and delete performance.
- Join performance.
- Aggregation performance.
- Concurrent reader and writer performance.
- Transaction commit latency.
- Database file size.
- Peak RAM usage.
- CPU utilization.
- Disk I/O.
- Startup time.
- Crash recovery time.
- Index construction time.
- Compaction performance.

Report P50, P95, P99, and maximum latency.

Test both warm-cache and cold-cache conditions.

Use YCSB-style workloads and appropriate transactional and analytical workloads.

Compare against SQLite, PostgreSQL, MongoDB, and other relevant systems using equivalent workloads, hardware, indexing, durability, and configuration settings.

Do not disable durability or security features merely to produce misleading benchmark results.

17. Performance Acceptance Targets

Treat the following as engineering targets, not guaranteed results.

- Indexed point lookups should scale without full-table scanning.
- Target single-digit millisecond P95 latency for suitable indexed point queries on appropriately provisioned SSD/NVMe hardware.
- Sustain efficient bulk insertion using configurable batches.
- Maintain bounded memory consumption even when database size exceeds available RAM.
- Avoid application freezing during large imports and queries.
- Support billion-record datasets without identifier overflow.
- Maintain transaction correctness under concurrent workloads.
- Recover successfully from simulated crashes.
- Scale throughput through partitioning and additional nodes where workload characteristics permit.

Record the exact hardware, storage device, operating system, record size, concurrency, durability settings, and database configuration for every benchmark.

If hardware is insufficient for a billion-record test, report the limitation and provide a reproducible benchmark command for suitable hardware.

Never mark an unexecuted benchmark as passed.

18. Testing and Quality Assurance

Implement:

- Unit tests.
- Integration tests.
- End-to-end tests.
- Property-based tests.
- Fuzz testing.
- Concurrency stress tests.
- Storage corruption tests.
- Crash recovery tests.
- Encryption tests.
- SQL correctness tests.
- Memory leak detection.
- Performance regression tests.
- Cross-platform compatibility tests.
- Database upgrade tests.
- Long-duration stability tests.

Use continuous integration for supported platforms.

Do not release a build with known critical data-loss, corruption, transaction correctness, or security vulnerabilities.

19. Development Phases

Phase 1 — Architecture and binary storage format.

Phase 2 — Persistent storage engine and CRUD.

Phase 3 — Indexing and query execution.

Phase 4 — SQL parser and query optimizer.

Phase 5 — ACID transactions, WAL, MVCC, and crash recovery.

Phase 6 — Encryption and security.

Phase 7 — Embedded SDK and cross-platform integration.

Phase 8 — Database server and networking.

Phase 9 — Partitioning, replication, and distributed architecture.

Phase 10 — ATOM DB Studio.

Phase 11 — Large-scale benchmarking and optimization.

Phase 12 — Production hardening, documentation, and release packaging.

Complete and verify each phase before declaring dependent features production-ready.

20. Required Deliverables

Deliver:

- Complete source code.
- Independently implemented database engine.
- ATOM DB command-line interface.
- ATOM DB server.
- ATOM DB Studio.
- Official developer SDKs.
- Windows installer.
- Android APK.
- Linux packages.
- macOS packages.
- Docker deployment configuration.
- Database file format specification.
- Architecture documentation.
- SQL compatibility documentation.
- Developer integration guides.
- English and Myanmar user guides.
- Security documentation.
- Benchmark scripts and actual benchmark reports.
- Test reports.
- CI/CD workflows.
- Release notes.

Maintain the following project documents:

- ARCHITECTURE.md
- IMPLEMENTATION_STATUS.md
- STORAGE_FORMAT.md
- SECURITY.md
- BENCHMARKS.md
- SDK_GUIDE.md
- SQL_COMPATIBILITY.md
- ROADMAP.md
- KNOWN_LIMITATIONS.md

21. Mandatory AI Development Instructions

You are acting as a senior database systems engineer, storage engine architect, security engineer, performance engineer, and cross-platform software developer.

Do not produce a mockup, simulated database, fake benchmark, placeholder implementation, or UI-only prototype.

Do not replace difficult components with an existing database engine.

Inspect the repository and development environment before modifying files.

Create a persistent implementation plan and track progress across development sessions.

Implement real functionality, compile it, execute tests, inspect failures, and fix verified problems.

Preserve existing database files and backward compatibility during updates.

Do not silently delete or overwrite user data.

Do not fabricate successful builds or benchmark results.

Do not repeatedly request approval for routine, non-destructive engineering decisions.

Request approval before destructive operations or significant paid infrastructure usage.

When blocked by hardware, credentials, missing dependencies, or platform limitations, document the exact blocker and continue with independent tasks.

Optimize based on profiling and measured performance.

Do not sacrifice data integrity or security for speed.

Continue implementing the system phase by phase. At the end of every development session, report completed functionality, executed tests, measured performance, unresolved problems, and the exact continuation point.

Begin with the core architecture and real persistent storage engine implementation.

Final objective: Build ATOM DB into a reliable, secure, independently implemented database ecosystem capable of efficiently handling large-scale transactional and analytical workloads across mobile devices, desktop computers, servers, and distributed clusters. ဒါအရင်လုပ်ပေး

## မြန်မာလို အနှစ်ချုပ်

Rust native database engine၊ Embedded offline/Server/Distributed modes၊ independent page storage/index၊ SQL/constraints၊ ACID/WAL/MVCC၊ encryption၊ backup၊ cross-platform Studio/SDK၊ migration၊ reproducible benchmark နှင့် production QA တို့သည် မူလရည်မှန်းချက်များ ဖြစ်သည်။ ဤစာရင်းသည် အားလုံးပြီးကြောင်း မဆိုလိုဘဲ feature တစ်ခုချင်းစီကို source၊ test နှင့် အမှန်တကယ် သိရှိထားသော ကန့်သတ်ချက်များဖြင့် စစ်ဆေးရန် ဖြစ်သည်။
