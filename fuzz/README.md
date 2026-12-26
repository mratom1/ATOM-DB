# Coverage-guided hostile-input campaign

This standalone, Linux-tested harness uses the pinned stable Rust toolchain and
LLVM's sanitizer-coverage guard instrumentation. It does **not** use libFuzzer,
is not ASan/MSan/TSan, and does not claim exhaustive coverage or production
security certification.

```sh
# In a development environment with Rust 1.90, cc, timeout, and locked crates:
cd fuzz
./run.sh 20000 6a31b41d9c240ee7
# Replay a saved crashing or timed-out input:
./run.sh --replay artifacts/crash.bin
```

The wrapper adds LLVM edge instrumentation only to the atomdb library crate.
The C guard callbacks and Rust driver are deliberately uninstrumented, so corpus
novelty is driven by actual engine edges, not mutator branches. The runtime
counts distinct reached guards and rejects guard capacity overflow. It runs a
single-threaded synthetic target; do not use these callbacks as a thread-safe
general-purpose runtime.

Targets use real public APIs: plaintext raw and relational file open/check/scan
with and without CRC32C repair; record-stream import; embedded SQL script and
prepared-tokenizer parsing; remote SQL event decoding. Corruption of valid CRCs
is deliberate because CRC is not authentication. File checks compare the source
bytes before and after; accepted trees must agree with scans. Failed import
must leave the destination logically empty at the original generation, and
failed SQL must preserve the committed generation. Synthetic fixtures include
overflow data, u64::MAX keys, typed constraints, FK, numeric and full-text indexes.

The initial valid seeds and deterministic mutator retain only fresh inputs
that discover previously unobserved guards (bounded corpus, round-robin
target selection). Coverage is reported as reached guard count, not a source
line percentage. Caps: 512 KiB input, 256 retained inputs and 64 MiB corpus,
1,000,000 maximum requested iterations, 2 GiB process virtual memory, 300s
wall time by default (ATOMDB_FUZZ_TIMEOUT configurable). A timeout/signal is
not a passing campaign. Before every invocation the current exact input is
saved in artifacts/current.bin; caught panic saves artifacts/crash.bin.
A completed successful run removes current.bin.

The harness is separate from normal builds; its target/artifacts are ignored.
It uses the locked existing engine dependencies and no third-party fuzz crate.
The current scope does not include authenticated-encrypted-file fuzz loops
(each hostile open may invoke Argon2id), actual remote TLS connections, or
all internal decoders; existing targeted encrypted tamper, TLS and seeded
decoder tests remain separate. Do not run against user data.

## မြန်မာလို အနှစ်ချုပ်

Malformed input/file/frame များကို စမ်း၍ panic၊ hang၊ မမှန်သော commit ဖြစ်မဖြစ် စစ်သည်။ Test data ကို user data နှင့် သီးခြားထားပါ။
