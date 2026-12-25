# Explicit authenticated surviving-snapshot recovery (development)
The engine remains 0.4.0; native raw v1, relational v2 and the ATOMENC1 physical format are unchanged.

Never silently downgrade or roll back an encrypted database. The ordinary encrypted open path is still strict: a failed authenticated envelope or either truncated/damaged superblock is an error. Explicit recovery is separate and can only recover a generation whose header independently authenticates and whose selected reachable data fully validates. It may discard later changes from the new output; it never changes the source. The operator must explicitly choose a generation; no automatic fallback even if only one candidate remains.

## Inspect and choose
Use the original password and optional external key file to authenticate the existing encrypted envelope. The source is opened with an OS-level read-only handle and the same exclusive database lock; if an exclusive lock cannot be obtained, stop rather than weaken locking. The inspection independently authenticates each slot using its file identity/mode/page size/slot ID/logical offset-bound AEAD, checks native header CRC and metadata, slot/generation parity, expected mode and page size, and physical availability of the committed data-page range. Inspection reports only metadata, never record values, and never chooses a generation.

    atomdb --encrypted SOURCE_PASSWORD_FILE [--key-file SOURCE_KEY_FILE] inspect-recovery SOURCE.atomdb
    atomdb --encrypted SOURCE_PASSWORD_FILE [--key-file SOURCE_KEY_FILE] rel-inspect-recovery SOURCE.atomdb

Statuses:
- Candidate: authenticated header, correct native metadata/slot/mode/page size and available committed byte range. This is NOT a declaration that every reachable page is authentic; the selected generation must pass full recovery validation.
- UnreadableOrUnauthenticated: missing/truncated/damaged/authentication-failed header slot, or an I/O error.
- InvalidNativeMetadata: AEAD authenticated but native header invalid.
- WrongSlot: generation and slot mismatch, or a nonempty generation-zero header.
- ModeOrPageSizeMismatch: authenticated header inconsistent with authenticated envelope.
- TruncatedCommittedData: advertised committed native pages not physically present or arithmetic invalid.

Generation zero is valid for an empty store; both identical original generation-zero headers are equivalent. When one complete empty header survives and the physical file ends within the other header slot, explicit empty recovery is allowed. Otherwise completed pages are required according to selected header. A candidate is not assumed newest when another slot is unavailable. The inspection/selection is reopened under its own lock at recovery; data is validated again. Wrong password/missing key/mismatched mode or invalid envelope aborts inspection and recovery, with no plaintext fallback.

## Recover selected generation

    atomdb --encrypted SOURCE_PASSWORD_FILE [--key-file SOURCE_KEY_FILE] recover-encrypted SOURCE.atomdb NEW.atomdb GENERATION OUTPUT_PASSWORD_FILE [OUTPUT_KEY_FILE]
    atomdb --encrypted SOURCE_PASSWORD_FILE [--key-file SOURCE_KEY_FILE] rel-recover-encrypted SOURCE.atomdb NEW.atomdb GENERATION OUTPUT_PASSWORD_FILE [OUTPUT_KEY_FILE]

Bracketed arguments are optional; omit brackets. Credential files contain exact bytes and should be secured. The generation is explicit and must be a currently authenticated eligible candidate. The output pathname must not exist; same source, symlink/hardlink/other existing destination rejected. Password and optional key file for the output are supplied explicitly. The source remains read-only at OS and storage wrapper layers; source transactions are disabled. The selected snapshot passes the engine's full reachable integrity check before a fresh encrypted compacted copy is built, and the staged result is reopened, checked, and compared byte-for-byte to selected source. Every visible relational table ID, name, schema and raw row value is preserved; deleted/obsolete/aborted records and later snapshots are not carried into the new file. No plaintext staging or normalization/repair in place.

Rust APIs: recovery::inspect, recovery::raw, recovery::relational, DatabaseMode, HeaderInspection/RecoveryInspection/RecoveryReport. The report records selected generation, both slot statuses, physical source bytes, visible copied tables/records and physical/logical output sizes. possible_later_commit_loss is true if any slot was invalid/unavailable or a newer candidate than selected exists. Even false does not guarantee adversarial rollback protection. The fresh output has its own generation history, salt, file identity and nonce stream. No source repair, no automatic source deletion, no destructive attempt counters.

## Safety and limits
If the selected snapshot's reachable tree, row data or AEAD fails, recovery aborts without publishing output. An authenticated but corrupt selected generation is not silently substituted with another candidate. To try a different candidate requires another explicit call and new destination. On normal error only private encrypted staging files created by the operation are cleaned. Power loss can leave encrypted staging or the published output; source remains untouched. Directory sync may fail after publication; check destination before retry. Recovery of overwritten/unauthenticated/deleted data, lost keys or arbitrary physical corruption is not guaranteed. All historical ciphertext remains in source.

No external monotonic anchor / cryptographic committed tree root / per-frame replay protection; an adversary can replay a whole previously valid file or an older same-position authenticated frame. Recovery does not prove an unavailable slot was newer, or that the chosen header is the most recent ever committed. Actual power loss, storage/controller torn sectors, hostile filesystem fuzzing, Android/macOS device validation, online recovery/repair, WAL/PITR and independent security review remain pending.
