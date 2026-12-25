# ATOM DB authenticated full snapshot archive v1
Separate from native .atomdb. Suggested suffix .atomenc (distinct from user Chunk Locker .atom). Binary bytes, all integers little-endian.
Header: magic ATOMBKP1 (8), database mode (1 raw, 2 relational; 1 byte), optional-key flag (0 or 1; 1 byte), encrypted-origin flag (0 legacy or plaintext-source, 1 protected-source; 1 byte), reserved zero (1 byte), random Argon2 salt (16), random XChaCha nonce prefix (16), committed byte length (u64). Total 52 bytes.
Ciphertext frames: exactly min(remaining, 1 MiB) bytes plus detached 16-byte Poly1305 tag. Always followed by final empty frame with 16-byte authentication tag. Frame count derives from authenticated length; no padding/trailing bytes.
Nonce = 16-byte prefix || u64 frame index. AAD = full 52-byte header || u64 index || u32 frame plaintext length || final flag byte (0 data, 1 final). Argon2id v1.3 fixed parameters m=65,536 KiB, t=3, p=1, 32-byte output, optional exactly-32-byte secret. Raw password bytes; no implicit truncation or normalization.
The archive length must equal 52 + committed_bytes + 16*(ceil(committed_bytes/1MiB)+1), checked for overflow. Restore must validate the entire archive, then validate restored database structure before publishing. Header/mode accepted only for formats stated here. Archive version is not database engine release version.

CLI:
- atomdb backup SOURCE.atomdb NEW.atomenc PRIVATE_PASSWORD_FILE [PRIVATE_BINARY_KEY_FILE]
- atomdb rel-backup SOURCE.atomdb NEW.atomenc PRIVATE_PASSWORD_FILE [PRIVATE_BINARY_KEY_FILE]
- atomdb verify-backup ARCHIVE PRIVATE_PASSWORD_FILE [PRIVATE_BINARY_KEY_FILE]
- atomdb restore NEW.atomdb ARCHIVE PRIVATE_PASSWORD_FILE [PRIVATE_BINARY_KEY_FILE]

Use a password file readable only by your OS user, and a separately generated random 32-byte key file if desired; never pass actual passwords in command arguments. Password file bytes are literal (including trailing newline). Keep both safe or recovery is impossible. New files only: existing names are rejected. Verify authenticates the envelope without restoring; restore additionally checks database structure. Ordinary restore explicitly creates a plaintext .atomdb only for origin flag 0. Protected-source archives (flag 1) reject plaintext restore and require direct encrypted restore; the encrypted restore API also supports older flag-0 archives. See LIVE_ENCRYPTION_FORMAT.md. See SECURITY.md for staging, historical page, and crash/durability caveats.
