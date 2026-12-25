# Seeded mutation fuzz and model-based property regressions (0.4.0)

Base exact private main 933a624168f8558a26c761a5493df5e87ffabb27,
tree c9582af10653e5abb7eb9c3b6b53f20f038b46de. No external engine or
dependency change, no product/storage format bump. Linux x86_64 Rust 1.90.

## Actual deterministic mutation campaigns

Command (release, locked offline):
    CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --release --locked --offline --lib seeded -- --test-threads=1 --nocapture

Final five mutation tests passed, zero failed, 37.51s. Fixed non-crypto
PRNG seeds, valid encoded corpus plus bounded arbitrary bytes and mutations
(insertion, deletion, bit flips, zeros, 0xff). These are actual in-process
mutation fuzz campaigns, not coverage-guided libFuzzer/AFL or proof of
absence of panics under arbitrary inputs. No attacker access or external
system test; synthetic disposable inputs only.

| Campaign | Seed (hex) | Mutations | Accepted format | Rejected |
|---|---|---:|---:|---:|
| Native header | addb519f72460153 | 100000 | 44056 | 55944 |
| Native page | same | 100000 | 42577 | 57423 |
| Anchor bytes + hex | 1441aabd53ff7201 | 100000 | 24554 binary format | 75446 binary |
| Actual encrypted journal AEAD | same | 20000 | 0 | 20000 |
| Typed row | 9981ba4f260cde73 | 100000 | 2739 | 97261 |
| Catalog incl numeric/text indexes | same | 100000 | 1027 | 98973 |
| Numeric posting descriptor | same | 100000 | 1243 | 98757 |
| Text hash bucket descriptor | same | 100000 | 9448 | 90552 |
| SQL token/parser/prepare | 7410abd8993cfe12 | 100000 | 4331 tokenized / 2042 parsed statements | 98761 rejection events |
| Actual SQL execution rollback scripts | 1432a1fefaa91772 | 2000 | 37 successful rollback | 1963 rejected |

Total 822,000 mutation inputs; anchor hex and SQL prepare additionally
exercise secondary parser on each input. SQL tokenization, statement
counts and rejection events are different stages (not exclusive totals).
Accepted formats are not a security certification or proof that the
bytes are authorized. Native header/page mutation explicitly recomputes
CRC on half matching-size cases, exercising deeper structural parser
rather than only rejecting checksum mismatch; checksum is not crypto.
All accepted decoded native pages/metadata re-encode and re-decode, all
accepted typed rows and index descriptors roundtrip exact bytes or
semantic catalog equivalence. SQL parser asserts progress on successful
statement. 2k actual SQL executions wrapped in BEGIN/ROLLBACK on a
disposable DB; integrity checked every attempt, original row unchanged,
no second record or published mutation. AEAD mutations use real file
cipher/nonce/tag, not a simulated authenticator. Anchor format acceptance
only parses public token; trusted external digest still required.

## Defensive decoder changes

Native header rejects wrong physical length before indexing, generation
zero with nonzero root/pages/count (impossible initial committed state),
and checked file-length overflow. Page decoder rejects zero ID and
unsupported physical page length before indexing. Previously internal
callers normally supplied exact fixed-size blocks; added guards make
decoder robust to directly malformed inputs. Existing encoded format and
valid old DB snapshots unchanged. Fixed-size targeted regression below.

## Actual seeded model-based properties

Command:
    CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --release --locked --offline --test property_model -- --test-threads=1 --nocapture

Two passed, zero failed, 10.97s.
- Raw 8 fixed seeds, 800 transaction attempts, 8,000 randomized put/delete/
  get operations over plain and encrypted databases, page sizes 4/8/16/32 KiB,
  bounded dirty/read buffers, random values including overflow and empty
  values, u64::MAX IDs. 591 committed / 209 rolled back, 32 actual reopens.
  Compare exact all records and integrity to independent in-memory
  BTreeMap oracle periodically, after reopens and final state.
- Indexed relational 4 fixed seeds, 400 transaction attempts, 1,600
  randomized inserts/updates/deletes, nullable numeric/text values, Myanmar
  text, emoji, distinct composed/decomposed UTF-8, unique numeric and
  nonunique numeric/text indexes. 296 commits / 104 rollbacks, 16 reopens,
  up to 20 deliberate unique-index conflict rollback checks. Compare
  exact table rows and numeric posting/text equality membership to
  independent BTreeMap reference periodically, after reopens and final.
  All checked integrity and index invariants passed.

These are deterministic generated-model properties, not an exhaustive
formal proof or proptest shrinking framework. Reproduce with fixed seeds
in tests. Test-only PRNG not used for crypto or production randomness.
Safe fixed case limits and bounded sample input values; not a prolonged
memory exhaustion, billion-row, full filesystem fault, independent
security review or coverage-guided campaign. No new Windows/Android
runtime run this checkpoint (PC unavailable); earlier checkpoints only.

Full Linux release locked offline regression: 95 passed, zero failed, five intentional crash-child helpers ignored (their parent tests invoke them). Unit suite 21 passed including impossible generation-zero, short decoder lengths and file offset overflow guards; property integration two passed in 11.70s. All preexisting storage, crypto, snapshot, journal, ABI, SQL and index tests passed.
