# Verified offline encrypted copy-compaction (development)
Engine stays 0.4.0; native v1/v2 and ATOMENC1 storage layout unchanged.

Compaction rebuilds only the current reachable raw key/value tree or every current relational table tree, then creates a packed catalog preserving table IDs, normalized names, column names/order/types/nullability, rows and raw encoded value bytes. It does not preserve old generations, aborted writes or historical pages in the output. It never modifies or deletes the source, including historical ciphertext; this is not secure deletion. Each destination receives its own random salt/file identity and independent XChaCha20-Poly1305 frame nonces, even when the explicit output password/key equals the source credentials.

## Use
Rust: open the protected source with Db::open_encrypted or RelDb::open_encrypted; call compact::encrypted_raw or compact::encrypted_relational with a fresh output pathname, explicit destination password, optional independent 32-byte key file. Existing plaintext compaction API remains fail-closed when handed encrypted source. No plaintext export/declassification.
CLI:

    atomdb --encrypted SOURCE_PASSWORD_FILE [--key-file SOURCE_KEY_FILE] compact-encrypted SOURCE.atomdb NEW.atomdb OUTPUT_PASSWORD_FILE [OUTPUT_KEY_FILE]
    atomdb --encrypted SOURCE_PASSWORD_FILE [--key-file SOURCE_KEY_FILE] rel-compact-encrypted SOURCE.atomdb NEW.atomdb OUTPUT_PASSWORD_FILE [OUTPUT_KEY_FILE]

Passwords and keys are literal credential file bytes, not command arguments; bracketed items optional. Existing destination including same source path, hardlink, symlink or directory is rejected. Do not overwrite source or reuse output pathname. No automatic deletion. Fresh output credentials can rotate offline (old source remains under old credentials). Compaction is not online or in-place. Storage mode/page size unchanged.

## Verification and memory
1. Acquire the existing exclusive source lock; require a protected, healthy committed database. Explicit recovery of a selected surviving authenticated generation is separate; see ENCRYPTED_RECOVERY.md.
2. Check reachable tree structure, checksums and per-page AEAD. Relational source check verifies every catalog/table and decodes each row.
3. Exclusively create a temporary file in the destination directory; initialize a fresh authenticated envelope before writing any database content; only encrypted bytes written. Use existing sorted bulk packer with an ordered snapshot cursor (bounded by tree depth/page structure plus individual record limit). Relational compaction packs each table independently, tracks bounded table IDs/root mappings, then packs the catalog and commits. Relational existing integrity check retains up to its documented maximum table count of 65,536 catalog descriptors; no assertion of strict process RSS. Rows are streamed, not all loaded.
4. Close and reopen the encrypted staged destination using output credentials; authenticate all reachable pages and compare every raw key/value byte against source (including overflow values). Relational checks compare all table IDs, names, schemas and row counts, then compare every raw encoded row byte across paired cursors. Empty tables and typed NULL values preserved.
5. Publish only verified ciphertext using existing tempfile no-clobber publication and Unix directory metadata sync. A concurrent destination creator is not overwritten. Normal failures remove only our own temp file. Power loss may leave an encrypted temp file; directory sync error after publication may leave destination existing. No claim of Windows directory-entry power-loss durability. Source lock held throughout.
The report contains source generation, visible records (not catalog records), table count (zero raw), source/destination logical file bytes and physical file bytes. The output starts a new generation history; compare source generation only as provenance. Healthy empty databases also supported; output may be same size as or larger than input if no stale pages, and this is valid.

## Threat model
No plaintext on disk from this operation; process memory, page cache, swap, deliberate result output and privileged runtime access remain outside encryption-at-rest guarantee. Source reachable authentication errors abort with no output. Unreachable stale corruption is not a reason to copy or preserve unused pages; compaction does not repair or certify historical snapshots. No rollback attacker guarantee, no in-place key rotation, no automatic key destruction. See LIVE_ENCRYPTION_FORMAT.md and SECURITY.md. Source encrypted files remain under old credentials and are untouched; retirement is a separate authorized action.
