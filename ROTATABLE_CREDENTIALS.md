# Optional ATOMENC2 online credential / KEK rewrap

ATOM DB engine release remains 0.4.0. New opt-in encrypted backing envelope
ATOMENC2, existing native raw v1 / relational v2, page layout and indexes
unchanged. Existing ATOMENC1 continues supported and remains the default
create_encrypted; older readers fail closed on new envelope. New
create_encrypted_rotatable uses independent random 256-bit data key (DEK)
wrapped by a password/optional key-file derived key-encryption key (KEK).

This is **online credential/KEK rewrap while the live exclusive handle remains
open**. It is not full data-key rotation or re-encryption. Old data key and
file identity do not change, existing encrypted page/superblock frames after
4096-byte envelope remain byte-identical. Old password/key cannot open a
successfully rewrapped current file via normal engine. However anyone who
saved an old wrapper or extracted DEK can still decrypt unchanged data
frames; attacker can replay old copied envelope absent external anchor.
No secure erasure guarantee for historical copies, SSD remanence or
process memory. True data-key rotation still requires non-destructive
copy/rekey (new random data key/identity) today; live incremental data-key
migration not implemented. Do not confuse with full online DEK revocation.

## Wire format and strict authentication

Physical envelope remains 4096 bytes; two 2048-byte credential slots.
All following encrypted header/page offsets unchanged. Each slot:
- 0..8 ASCII ATOMENC2, byte 8 mode (1 raw / 2 relational), byte 9 optional
  external key flag, byte 10 slot index, byte 11 reserved zero.
- 12..16 little endian u32 page size; 16..32 random file identity;
  32..40 little endian u64 credential generation; 40..56 random Argon2 salt.
- 56..80 independent random XChaCha nonce; 80..112 wrapped encrypted
  32-byte DEK, 112..128 detached authentication tag. KEK derives via existing
  Argon2id (64 MiB, time cost 3, parallelism 1, optional 32-byte key secret).
  Wrap AAD = exact bytes 0..80 (magic, mode, slot, identity, generation,
  page size, salt, nonce). No DEK plaintext on disk.
- 128..152 independent random DEK seal nonce, 152..2032 reserved zero,
  2032..2048 DEK-authenticated metadata seal tag; DEK XChaCha20-Poly1305
  authenticated empty message with AAD bytes 0..2032. Authenticates other
  credential slot metadata even if old password unwraps only one slot.
- Data page AEAD key = random DEK, same native per-frame AAD domain
  ATOMENC1 and random nonce rules; envelope wrapper uses distinct ATOMENC2
  AAD and independent nonces. No custom crypto. Raw DEK state uses
  Zeroizing buffer, existing audited RustCrypto primitives.

Normal open requires both slots structurally valid and matching file
identity/mode/page size, credential generations differ at most one;
derive supplied KEK(s), unwrap at least one DEK, then authenticate both
metadata seals with that DEK. Highest authenticated slot generation must
unwrap with supplied credentials; old credential can't make the engine
fall back to lower slot. When generations equal, both must unwrap with
current creds; same DEK required. No automatic fallback on malformed/
torn slot. CredentialStatus reports generation and redundant=true only
when both slots share latest generation.

## Live rewrap ordering

Authenticated normal locked handle, healthy data headers required.
Prepare both new credential slots in memory before any write using fresh
independent salts/nonces; generation increments checked. Write inactive
slot then sync_all, then other slot then sync_all; acknowledge only after
both persisted. Current DEK, identity, page sizes, logical/physical data
generation not changed. SharedDb/SharedRelDb serializes rewrap with existing
writes and snapshots remain readable. No claim of simultaneous physical
I/O. Invalid password length rejected before mutation. Serious write/sync
failure poisons handle (drop/reopen). External rollback anchor exact
ciphertext digest necessarily changes; explicitly advance trusted
checkpoint after rewrap using same external-trust policy.

Actual abort after first slot sync with both still intact: new credential
opens highest gen, redundant=false; old credential rejected by normal open
even though older valid slot can independently unwrap old DEK. Complete
redundancy by explicitly rotating again from authorized current handle.
After second slot sync, new credential opens redundant=true even if
process aborted before acknowledgment. Torn/partial slot: strict normal
open refuses both, regardless of password. No automatic in-place repair or
rollback to old credential. Explicit slot inspection/recovery below.

## Compatibility and explicit recovery

- Existing ATOMENC1 normal files read unchanged. Calling rotate_credentials
  on legacy or plaintext refuses; create distinct NEW v2 file via checked
  encrypted_raw_rotatable/encrypted_relational_rotatable copy-compaction.
  Fresh DEK/identity, all schema/index/rows compared, no plaintext staging.
  Old legacy file unchanged and still readable by old credentials, as intended.
- Backup of v2 reads authenticated logical snapshot using current DEK;
  existing restore creates default v1 with fresh credentials, not silent
  page-key reuse; choose explicit v2 checked copy afterward. Optional raw
  Unix commit-intent journal compatible with v2 encrypted page key, journal
  pending normal-open guard retained. Encrypted copies/restores refuse
  orphan pending destination journal rather than publish blocked output.
- rotation::inspect_slots independently authenticates candidates for
  given supplied credentials, outputs only authenticated slot/generation/
  mode/page size. No unauthenticated candidate accepted.
- Explicit rotation::recover_raw / recover_relational takes NEW output,
  chosen credential slot (0/1), credential generation and explicit
  authenticated data-header generation, source creds and fresh destination
  creds. Read-only exclusive source lock, selected slot KEK+DEK auth,
  selected data superblock authenticated, full semantic integrity,
  fresh rotatable encrypted output staged/reopened/byte-compared using
  existing checked compaction. Never edits source, clears slot, deletes
  files or overwrites destination. Always warns possible later data/
  credential intent loss. Not automatic revival of old password. An
  independently trusted latest external checkpoint remains necessary
  against adversarial replay and caller authorization of recovery.
  Pending journal may contain newer intended commit than selected data
  header; explicit slot salvage may lose it; no combined automatic recovery.

## Rust / CLI

    let mut db = Db::create_encrypted_rotatable(path, 4096, password, key)?;
    let status = db.rotate_credentials(new_password, new_key)?;
    // status.generation incremented, status.redundant true; DEK unchanged.

Same methods RelDb and shared owner rotation. Existing encrypted open detects
v1/v2; raw/relational mode still strict. CLI with encrypted old credentials:
    atomdb --encrypted PASSWORD_FILE rotatable-create FILE.atomdb [PAGE_SIZE]
    atomdb --encrypted PASSWORD_FILE rel-rotatable-create FILE.atomdb [PAGE_SIZE]
    atomdb --encrypted PASSWORD_FILE credential-status FILE.atomdb
    atomdb --encrypted PASSWORD_FILE rotate-credentials FILE.atomdb NEW_PASSWORD_FILE [NEW_KEY_FILE]
    atomdb --encrypted PASSWORD_FILE rel-rotate-credentials FILE.atomdb NEW_PASSWORD_FILE [NEW_KEY_FILE]
    atomdb --encrypted PASSWORD_FILE rotatable-copy FILE.atomdb NEW.atomdb DEST_PASSWORD_FILE [DEST_KEY_FILE]
    atomdb --encrypted PASSWORD_FILE rel-rotatable-copy FILE.atomdb NEW.atomdb DEST_PASSWORD_FILE [DEST_KEY_FILE]
    atomdb --encrypted PASSWORD_FILE credential-inspect FILE.atomdb
    atomdb --encrypted PASSWORD_FILE credential-recover FILE.atomdb NEW.atomdb SLOT CREDENTIAL_GENERATION DATA_GENERATION DEST_PASSWORD_FILE [DEST_KEY_FILE]
    atomdb --encrypted PASSWORD_FILE rel-credential-recover FILE.atomdb NEW.atomdb SLOT CREDENTIAL_GENERATION DATA_GENERATION DEST_PASSWORD_FILE [DEST_KEY_FILE]

Password files contain exact bytes; do not use command-line inline passwords.
Explicit output path never overwritten. No automatic v1 migration or version
bump. Native C/Dart/JNI rotate-specific APIs not yet exposed; existing
native open can detect v2 via same updated engine. Linux runtime tested
process abort and simulated torn slot; physical power-loss guarantee,
Windows/Android/macOS/iOS exact checkpoint runtime still pending.
See ROTATABLE_CREDENTIALS_TEST_REPORT.md.
