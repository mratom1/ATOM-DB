#ifndef ATOMDB_H
#define ATOMDB_H
#define ATOMDB_PRODUCT_VERSION "0.4.1"
#include <stddef.h>
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
/* ABI version 1. All text is UTF-8, length-delimited, not NUL-terminated.
 * All caller buffers must be valid for the specified lengths and aligned
 * for their declared types; never retain borrowed callback pointers.
 * A handle is process-local, not a pointer. Calls are synchronous. */
enum atomdb_status { ATOMDB_OK=0, ATOMDB_NOT_FOUND=1, ATOMDB_INVALID=2,
 ATOMDB_IO=3, ATOMDB_CORRUPT=4, ATOMDB_EXISTS=5, ATOMDB_BUSY=6,
 ATOMDB_PANIC=7, ATOMDB_CANCELLED=8, ATOMDB_POISONED=9,
 ATOMDB_DENIED=10, ATOMDB_AUTH_REQUIRED=11, ATOMDB_RATE_LIMITED=12, ATOMDB_LIMIT=13, ATOMDB_CONFLICT=14 };
enum atomdb_open_flags { ATOMDB_CREATE=1, ATOMDB_RELATIONAL=2, ATOMDB_ENCRYPTED=4, ATOMDB_JOURNALED=8 };
enum atomdb_tag { ATOMDB_NULL=0, ATOMDB_INTEGER=1, ATOMDB_UNSIGNED=2,
 ATOMDB_REAL=3, ATOMDB_BOOLEAN=4, ATOMDB_TEXT=5, ATOMDB_BLOB=6, ATOMDB_UUID=7, ATOMDB_DECIMAL=8, ATOMDB_DATE=9, ATOMDB_TIME=10, ATOMDB_TIMESTAMP=11, ATOMDB_JSON=12 };
enum atomdb_event_kind { ATOMDB_COLUMNS=1, ATOMDB_ROW=2, ATOMDB_AFFECTED=3, ATOMDB_TRANSACTION=4 };
typedef uint64_t atomdb_handle;
typedef struct atomdb_value {
 uint32_t tag, reserved;
 int64_t integer;
 uint64_t unsigned_value;
 double real;
 const uint8_t *bytes;
 size_t len;
} atomdb_value;
typedef struct atomdb_event {
 uint32_t kind, reserved;
 const atomdb_value *values;
 size_t count;
 uint64_t affected;
} atomdb_event;
typedef int32_t (*atomdb_raw_callback)(void *,uint64_t,const uint8_t *,size_t);
typedef int32_t (*atomdb_sql_callback)(void *,const atomdb_event *);
/* 0=row, 1=EOF, other=cancel. Fill ID and every slot; byte pointers
   remain valid until the next callback or return from the bulk API.
   Sorted unique IDs, empty unindexed relational table, atomic commit. */
typedef int32_t (*atomdb_bulk_row_callback)(void *,uint64_t *,atomdb_value *,size_t);
int32_t atomdb_bulk_insert_sorted(atomdb_handle,const uint8_t *,size_t,uint64_t,atomdb_bulk_row_callback,void *,uint64_t *);
/* Local relational primary-key lookup, no SQL parser. ROW callback exactly
 * once on success, with the unsigned ID first and schema columns after it.
 * Missing row -> NOT_FOUND, unknown table -> INVALID, no callback.
 * Type mask must include all base types. No remote handle accepted. */
int32_t atomdb_relational_get(atomdb_handle handle,const uint8_t *table,size_t table_len,
 uint64_t id,uint64_t accepted_type_mask,atomdb_sql_callback callback,void *user);

uint32_t atomdb_abi_version(void);
/* Thread-local diagnostic; required length includes NUL. Null/0 queries size. */
size_t atomdb_last_error(uint8_t *out,size_t capacity);
/* Create with page size 0 (default 4096) or supported page size.
 * Open existing requires page_size=0. Encryption requires password and
 * optional exact 32-byte key; plaintext requires empty password/key.
 * JOURNALED requires RELATIONAL + ENCRYPTED; supported Unix platforms only. */
int32_t atomdb_open(const uint8_t *path,size_t path_len,uint32_t flags,uint32_t page_size,
 const uint8_t *password,size_t password_len,const uint8_t *key,size_t key_len,atomdb_handle *out);
/* Managed encrypted journaled relational directory (Unix only). Capability 1
 * if compiled; 0 unavailable. create=0/1, open page_size=0. Minimum trusted
 * checkpoint optional exact 24 bytes: identity[16] + uint64 epoch LE. */
uint32_t atomdb_managed_capability(void);
int32_t atomdb_managed_open(const uint8_t *path,size_t path_len,uint32_t create,uint32_t page_size,
 const uint8_t *password,size_t password_len,const uint8_t *key,size_t key_len,
 const uint8_t *manager,size_t manager_len,const uint8_t *minimum,size_t minimum_len,atomdb_handle *out);
int32_t atomdb_managed_checkpoint(atomdb_handle handle,uint8_t *out,size_t out_len);
int32_t atomdb_managed_rotate(atomdb_handle handle,uint64_t expected_epoch,
 const uint8_t *password,size_t password_len,const uint8_t *key,size_t key_len,uint64_t *new_epoch);

/* Consistent authenticated archive; restore verifies before publishing a new
 * encrypted database. Existing destinations never overwritten. */
int32_t atomdb_rel_backup(atomdb_handle handle,const uint8_t *path,size_t path_len,
 const uint8_t *password,size_t password_len,const uint8_t *key,size_t key_len);
int32_t atomdb_restore_encrypted(const uint8_t *source,size_t source_len,const uint8_t *dest,size_t dest_len,
 const uint8_t *archive_password,size_t archive_password_len,const uint8_t *archive_key,size_t archive_key_len,
 const uint8_t *db_password,size_t db_password_len,const uint8_t *db_key,size_t db_key_len);
/* Optional native PQ owner API. Feature capability bit 1: detached Rust
 * recovery, bit 2: mandatory PQ-only ATOMENC3 C create/open/rotate.
 * Owner private raw key bytes are high privilege: securely keep/zeroize
 * caller-owned buffers, do not send/store them in a remote verifier.
 * All output buffers must be valid and exact length; anchor retained
 * independently and updated only after successful committed operations. */
#define ATOMDB_PQ_PUBLIC_KEY_BYTES 1184
#define ATOMDB_PQ_PRIVATE_KEY_BYTES 2400
#define ATOMDB_ROLLBACK_ANCHOR_BYTES 112
uint32_t atomdb_pq_owner_capability(void);
/* 1 if explicit new PQ relational adaptive compression creation is supported. */
uint32_t atomdb_pq_compression_capability(void);
int32_t atomdb_pq_owner_keypair(uint8_t *public_out,size_t public_len,uint8_t *private_out,size_t private_len);
/* relational: 0 raw, 1 legacy relational, 2 adaptive compression (new database only). */
int32_t atomdb_pq_only_create(const uint8_t *path,size_t path_len,uint32_t relational,uint32_t page_size,
 const uint8_t *public_key,size_t public_len,atomdb_handle *out);
int32_t atomdb_pq_only_open_anchored(const uint8_t *path,size_t path_len,uint32_t relational,
 const uint8_t *public_key,size_t public_len,const uint8_t *private_key,size_t private_len,
 const uint8_t *anchor,size_t anchor_len,atomdb_handle *out);
int32_t atomdb_capture_rollback_anchor(atomdb_handle handle,uint8_t *out,size_t out_len);
int32_t atomdb_pq_only_rotate(atomdb_handle handle,const uint8_t *public_key,size_t public_len,uint64_t *generation);
/* Fresh independent DEK and identity, verified no-clobber copy; source unchanged. */
int32_t atomdb_pq_fresh_copy(atomdb_handle handle,const uint8_t *path,size_t path_len,
 const uint8_t *public_key,size_t public_len,const uint8_t *private_key,size_t private_len,uint8_t *anchor_out,size_t anchor_len);
int32_t atomdb_close(atomdb_handle handle);
/* Exclusive local embedded handle only. Read cache may be zero; both
 * budgets <=64 MiB; dirty staging >= page size. Not an OS memory quota. */
int32_t atomdb_configure_buffers(atomdb_handle handle,size_t read_bytes,size_t dirty_bytes);
/* Experimental, ordinary local relational only. Re-enable on each open.
 * Two-header reachability, no journal/PITR/shared/managed mode. */
typedef struct {
 uint64_t available,reused_allocations,refreshes,promoted_after_commit;
 uint32_t bitmap_limited,reserved;
} atomdb_reuse_stats;
int32_t atomdb_enable_relational_reuse(atomdb_handle handle,size_t bitmap_bytes,size_t free_page_limit,uint64_t refresh_growth_pages);
int32_t atomdb_relational_reuse_stats(atomdb_handle handle,atomdb_reuse_stats *out);

int32_t atomdb_raw_put(atomdb_handle handle,uint64_t key,const uint8_t *bytes,size_t len);
int32_t atomdb_raw_get(atomdb_handle handle,uint64_t key,atomdb_raw_callback callback,void *user);
int32_t atomdb_raw_delete(atomdb_handle handle,uint64_t key);
int32_t atomdb_raw_scan(atomdb_handle handle,uint64_t low,uint64_t high,atomdb_raw_callback callback,void *user);
int32_t atomdb_check(atomdb_handle handle,uint64_t *tables,uint64_t *records);
/* Actual committed native relational header generation, not an LSN. */
int32_t atomdb_relational_generation(atomdb_handle handle,uint64_t *generation);
/* Zero params executes one atomic script; nonzero executes one prepared
 * statement. BOOL uses unsigned_value 0/1. Reserved fields must be zero.
 * Callback returns nonzero to cancel/rollback prior to transaction event;
 * commit/rollback event result ignored because resolution already occurred.
 * Earlier result events are provisional. Callback can be NULL to discard.
 * Same handle re-entry returns BUSY. Do not close from a callback. */
int32_t atomdb_sql(atomdb_handle handle,const uint8_t *sql_text,size_t sql_len,
 const atomdb_value *params,size_t param_count,atomdb_sql_callback callback,void *user);
/* Extended typed SQL entry point: UUID is exactly 16 network-order bytes.
 * Legacy atomdb_sql refuses UUID parameters and row results. */
int32_t atomdb_sql_v2(atomdb_handle handle,const uint8_t *sql_text,size_t sql_len,
 const atomdb_value *params,size_t param_count,atomdb_sql_callback callback,void *user);
/* Opt in to known typed values; bit N accepts value tag N. Base bits 0..6
 * mandatory. UUID 16 bytes; DECIMAL 17 canonical little-endian coefficient
 * and scale bytes. Legacy entries remain fixed masks 0x7f / 0xff. */
#define ATOMDB_BASE_TYPES UINT64_C(0x7f)
#define ATOMDB_UUID_TYPES UINT64_C(0xff)
#define ATOMDB_DECIMAL_TYPES UINT64_C(0x1ff)
/* DATE integer=days since Unix epoch; TIME unsigned=us since midnight;
 * TIMESTAMP integer=UTC us since Unix epoch. */
#define ATOMDB_TEMPORAL_TYPES UINT64_C(0xfff)
/* JSON bytes are exact validated UTF-8 document text, not a C string. */
#define ATOMDB_JSON_TYPES UINT64_C(0x1fff)
int32_t atomdb_sql_with_types(atomdb_handle handle,const uint8_t *sql_text,size_t sql_len,
 const atomdb_value *params,size_t param_count,uint64_t accepted_type_mask,
 atomdb_sql_callback callback,void *user);
/* Embedded local typed batch in exactly one native transaction.
 * All statements parsed/bound first; 512 statements, 16 MiB parameter bytes.
 * Optional new symbol: older SDKs must not emulate atomicity via separate calls. */
int32_t atomdb_sql_batch_with_types(atomdb_handle handle,const uint8_t *sql_text,size_t sql_len,
 const atomdb_value *params,size_t param_count,uint64_t accepted_type_mask,
 atomdb_sql_callback callback,void *user);
/* Single parsed read-only query; rejects writes and scripts before execution.
 * API restriction only; plaintext files themselves do not have owner proof. */
int32_t atomdb_sql_read_only(atomdb_handle handle,const uint8_t *sql_text,size_t sql_len,
 const atomdb_value *params,size_t param_count,uint64_t accepted_type_mask,
 atomdb_sql_callback callback,void *user);

/* Optional remote SDK: 0 unavailable, 1 classical TLS, 2 strict hybrid TLS.
 * For key login provide a pinned 16-byte database ID and locally protected
 * ML-DSA-65 PKCS#8 DER; both lengths zero selects password-only auth.
 * The DER stays on the client. Use atomdb_close for the remote handle. */
uint32_t atomdb_remote_capability(void);
int32_t atomdb_remote_open(const uint8_t *addr,size_t addr_len,const uint8_t *hostname,size_t hostname_len,
 const uint8_t *ca,size_t ca_len,const uint8_t *user,size_t user_len,const uint8_t *password,size_t password_len,
 const uint8_t *db_identity,size_t db_identity_len,const uint8_t *private_der,size_t private_der_len,
 uint32_t timeout_ms,atomdb_handle *out);
/* Require strict PQ PKI: all ML-DSA-65 certificates, handshake and trusted
 * roots, with strict hybrid key exchange. Fails closed if unsupported.
 * Unlike the old open symbol, this does not permit classical PKI. */
int32_t atomdb_remote_open_pq_cert(const uint8_t *addr,size_t addr_len,const uint8_t *hostname,size_t hostname_len,
 const uint8_t *ca,size_t ca_len,const uint8_t *user,size_t user_len,const uint8_t *password,size_t password_len,
 const uint8_t *db_identity,size_t db_identity_len,const uint8_t *private_der,size_t private_der_len,
 uint32_t timeout_ms,atomdb_handle *out);
/* One bounded remote statement. Provisional rows, final status OK.
 * Cancellation or transport failure can leave a write outcome uncertain. */
int32_t atomdb_remote_sql(atomdb_handle handle,const uint8_t *sql_text,size_t sql_len,
 const atomdb_value *params,size_t param_count,uint64_t accepted_type_mask,uint32_t max_rows,uint32_t max_bytes,
 atomdb_sql_callback callback,void *user);

/* Explicit atomic batch: up to 256 bounded prepared DML/SELECT statements.
 * All permissions checked before execution; no transaction spans requests.
 * Callback events provisional until status OK; no blind retry on I/O errors. */
int32_t atomdb_remote_batch(atomdb_handle handle,const uint8_t *sql_text,size_t sql_len,
 const atomdb_value *params,size_t param_count,uint64_t accepted_type_mask,uint32_t max_rows,uint32_t max_bytes,
 atomdb_sql_callback callback,void *user);

/* Native parsed read-only remote query; same server ACL applies. */
int32_t atomdb_remote_query(atomdb_handle handle,const uint8_t *sql_text,size_t sql_len,
 const atomdb_value *params,size_t param_count,uint64_t accepted_type_mask,uint32_t max_rows,uint32_t max_bytes,
 atomdb_sql_callback callback,void *user);

/* Optional bounded multi-request read snapshot + atomic final batch.
 * One per authenticated connection; no database writer lock between calls.
 * Snapshot expires/aborts on errors, disconnect or account revocation.
 * COMMIT conflict means no mutation committed; transport error is ambiguous.
 * The final batch supports existing typed DML/read scope, not DDL or arbitrary
 * writable statements across requests. Do not blindly retry. */
uint32_t atomdb_remote_snapshot_capability(void);
int32_t atomdb_remote_snapshot_begin(atomdb_handle handle);
int32_t atomdb_remote_snapshot_rollback(atomdb_handle handle);
int32_t atomdb_remote_snapshot_query(atomdb_handle handle,const uint8_t *sql_text,size_t sql_len,
 const atomdb_value *params,size_t param_count,uint64_t accepted_type_mask,uint32_t max_rows,uint32_t max_bytes,
 atomdb_sql_callback callback,void *user);
int32_t atomdb_remote_snapshot_commit(atomdb_handle handle,const uint8_t *sql_text,size_t sql_len,
 const atomdb_value *params,size_t param_count,uint64_t accepted_type_mask,uint32_t max_rows,uint32_t max_bytes,
 atomdb_sql_callback callback,void *user);

#ifdef __cplusplus
}
#endif
#endif
