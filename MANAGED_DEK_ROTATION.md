# Managed relational data-key rotation (0.4.0 development)

This is actual **DEK replacement**, not ATOMENC2 credential/KEK rewrap. An opt-in managed directory contains a private process lock, authenticated durable CURRENT manifest and native journaled encrypted .atomdb epoch files. A fresh independently random DEK re-encrypts all committed logical native pages (including historical copy-on-write pages), preserving database identity, table/catalog/page IDs and row versions. Authenticated manifest stores identity, random file ID, epoch, minimum data generation and minimum credential generation. Independent random management key is distinct from DB password/key. File/path bounds, private Unix permissions, no symlinks or hard links for active files, exact authenticated envelope and directory locking. No new underlying engine or crypto primitive.

1. Open source with exclusive journal-aware DB lock, verify current semantic integrity and authenticated pages; reject pending journal until explicit recovery.
2. Quiesce shared readers/writers under the owner mutex. Copy to a random new private epoch file, re-encrypt with fresh DEK and new wrapping credentials, preserve identity and increment data/credential generations. Reopen candidate, authenticate and compare every committed logical byte except the explicitly advanced superblock, check actual relational data/index integrity. No plaintext file or unbounded data collection.
3. Sync candidate and directory, atomically rename+sync authenticated CURRENT. Only then swap the live in-process handle. Existing snapshots remain readable because page IDs and old committed versions were copied; stale optimistic writes conflict due generation advancement. Existing authorized server sessions can continue without reconnecting because database identity is preserved. All operations wait during the copy; this is **quiesced live handle cutover, not nonblocking online rotation**.
4. Previous epoch file/ciphertext is retained untouched for explicit operator retention/retirement; no automatic destructive action. Old credentials cannot open the current managed epoch. Historical files/copies remain decryptable by their historical credentials; key destruction/secure erasure on SSD/HSM and remote copies not asserted. Do not serve retired paths. A trusted directory and external current epoch/identity are operational requirements.

On any CURRENT publication error, poison old live handle (rename may already have occurred); reopen and inspect authenticated manifest rather than retry blindly. If process aborts before manifest rename, managed reopen uses old epoch; after rename, process crash recovery opens new epoch (physical power loss not simulated). Both old and new generation files have explicit unique paths; no fallback to previous epoch when wrong password. Caller must retain checkpoint externally to reject malicious replay of old valid manifest, and exact external ciphertext anchor for within-epoch rollback. No claim that colocated management key or manifest alone defeats adversarial whole-directory rollback. File-level journal remains authenticated COW intent journal, not general logical WAL/PITR.

## Existing data / offline CLI (Unix)

All password/secret files are private single-link regular files, chmod 600. Use new paths.
```sh
atomdb managed-key-generate NEW_MANAGEMENT_KEY_FILE
atomdb --encrypted old-password-file managed-rel-create NEW_MANAGED_DIR MANAGEMENT_KEY_FILE 4096
atomdb --encrypted old-password-file managed-rel-sql NEW_MANAGED_DIR MANAGEMENT_KEY_FILE "CREATE TABLE t(id UNSIGNED PRIMARY KEY,v TEXT); INSERT INTO t VALUES(1,'မြန်မာ');"
atomdb --encrypted old-password-file managed-rel-status NEW_MANAGED_DIR MANAGEMENT_KEY_FILE
atomdb --encrypted old-password-file managed-rel-rekey NEW_MANAGED_DIR MANAGEMENT_KEY_FILE new-password-file
atomdb --encrypted new-password-file managed-rel-check NEW_MANAGED_DIR MANAGEMENT_KEY_FILE
# adopt existing encrypted relational database (source preserved):
atomdb --encrypted old-password-file managed-rel-import EXISTING.atomdb MANAGEMENT_KEY_FILE NEW_MANAGED_DIR new-password-file
```

Pending journal inspection/recovery (stopped service only):
```sh
atomdb --encrypted current-password-file managed-rel-inspect DIR MANAGEMENT_KEY_FILE
# Use exact identity, epoch and authenticated intended generation from inspection:
atomdb --encrypted current-password-file managed-rel-recover DIR MANAGEMENT_KEY_FILE IDENTITY_HEX EPOCH INTENDED_GENERATION new-password-file
```
The authenticated pending intended generation is verified in a read-only locked source. Recovery reconstructs only the intended and intended+1 authenticated native superblock, copies every committed page to fresh DEK, verifies exact target, preserves old .atomdb and WAL bytes, and atomically activates a new managed epoch with same identity. Crash before journal intent preserves prior committed state and needs no pending recovery; crash after intent or header can recover intended. Explicit recovery refuses wrong generation, identity or epoch. Never silently discard data or repair in-place.

## Live strict PQ relational server (Unix, server-pq)

The same configured backend identity and AUTH3 account proof remain valid after data-key rotation. Provision AUTH3 users against identity printed by managed status; strict ML-DSA certificate chain separately.
```sh
atomdb-server serve-rel MANAGED_DIR db-password-file users-file tls-cert.pem tls-key.pem audit.log 127.0.0.1:7040 --managed-key-file management.key --require-owner-keys --strict-pq-certs --data-key-rotation-stdin --account-reload-stdin
```
Local trusted stdin only, not remote SQL or role. Tabs below are actual separators:
```text
rekey-status
rekey<TAB>EXPECTED_EPOCH<TAB>NEW_PASSWORD_FILE[<TAB>NEW_DB_KEY_FILE]
status
reload<TAB>EXPECTED_AUTH3_FINGERPRINT<TAB>NEW_AUTH3_STORE
```
A stale epoch refuses repeated rotation. Operator response DEK-CONTROL OK only after durable manifest and live swap. Active server's existing TCP session can proceed after rotation; client deadlines may expire on long copy, so application must treat uncertain mutations carefully. Management password/DEK files stay local; no remote process control. On restart use new **data** credential (account passwords remain separate). Keep management key and current epoch independently protected. Do not reuse existing passwords as management key.

## Developer API

Rust: `ManagedRelDb::create/open/open_with_checkpoint/import_existing/rotate_data_key/inspect_pending/recover_pending`; `shared()` retains current native journaled handle across rotation. C: `atomdb_managed_capability` returns 1 on supported Unix builds; `atomdb_managed_open`, `atomdb_managed_checkpoint`, `atomdb_managed_rotate`; existing relational SQL/check/backup and close work on the managed handle. Minimum checkpoint 24 bytes (identity 16 + epoch LE u64). Python:
```python
import os
from atomdb import connect_managed
# Store independently in protected key custody; do not regenerate on open.
manager_key = os.urandom(32)
with connect_managed("new-dir", password=old_pw, management_key=manager_key, create=True) as db:
    db.execute("CREATE TABLE items(id UNSIGNED PRIMARY KEY, label TEXT)")
    db.execute("INSERT INTO items VALUES(1,'မြန်မာ')")
    current = db.checkpoint()
    new_epoch = db.rotate_data_key(int.from_bytes(current[16:], "little"), new_pw)
    trusted_checkpoint = db.checkpoint()
    print(db.query("SELECT * FROM items"))
# On restart pass new_pw, manager_key, and minimum_checkpoint=trusted_checkpoint.
```
Unix only; Windows native SDK compile/runtime supports previously implemented embedded features, not managed directory cutover. Journaled data recovery and live AQ control are development features with actual tests, not independent certification. Apple/Android actual runtime and physical power-loss proof remain outstanding.

Sources: src/managed_rotation.rs, src/rotatable_envelope.rs, src/encrypted_file.rs, src/journal.rs, src/relational.rs, src/snapshot.rs, src/{main,ffi}.rs, src/bin/atomdb-server.rs, include/atomdb.h, sdk/python/atomdb.py. Test functions unit managed_rotation::tests, tools/qa/managed_dek_e2e.py, tools/qa/managed_local_sdk_e2e.py, examples/managed_rotation_bench.rs. Exact results in MANAGED_DEK_ROTATION_TEST_REPORT.md.

Externally trusted minimum checkpoint export (24-byte identity + epoch, non-secret but store outside the replayable directory):
```sh
atomdb --encrypted new-password-file managed-rel-checkpoint DIR MANAGEMENT_KEY_FILE NEW_CHECKPOINT_FILE
atomdb --encrypted new-password-file managed-rel-verify-checkpoint DIR MANAGEMENT_KEY_FILE TRUSTED_MINIMUM_FILE
```
For a managed server, add `--managed-minimum-checkpoint-file TRUSTED_MINIMUM_FILE` at startup. Trusted operator stdin `rekey-checkpoint<TAB>NEW_CHECKPOINT_FILE` creates a no-clobber checkpoint after a successful cutover. This is an epoch lower bound and identity check, not an authenticated ancestor chain across higher epochs; use independent exact rollback anchor to detect same-epoch ciphertext divergence. For independent durable AUTH3 account-state history add the distinct account activation management key and journal options in ACCOUNT_DURABLE_ACTIVATION.md. The same trusted stdin stream can export account checkpoint via `checkpoint<TAB>NEW_FILE`. No operator control is exposed through remote SQL.
