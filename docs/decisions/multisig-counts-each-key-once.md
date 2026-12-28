# multisig-counts-each-key-once

Status: current
Symbols: `collect_valid_signatures`; `Multisig::verify`; `seen_keys`

## Choice

A multisig threshold counts distinct public keys. A repeated signature from the same key adds nothing.

## Because

`collect_valid_signatures` walks each signature, finds the first matching public key, and inserts that key index into `seen_keys`. A second signature that matches the same key is skipped. `verify` then compares the unique index count to `threshold`. `Multisig::new` already rejects a duplicate public key in the configured set. The test `a_repeated_signature_counts_once` feeds the same signature twice into a 2-of-3 and expects `verify` to return false. A later agent that counted `signatures.len()`, or that pushed every successful verify without `seen_keys`, would let one maintainer meet a threshold alone. `docs/governance-crypto-library.md` shows a 3-of-5 example and does not record this uniqueness rule.

## Rejected

Counting every valid signature in the input list. Treating two encodings of the same signer as two approvals. Requiring the caller to deduplicate before `verify`.

## Falsify

`collect_valid_signatures` returns two indices for two copies of one valid signature, or `verify` returns true for a 2-of-3 whose only valid signatures are repeats of one key.

## Anchors

`collect_valid_signatures` and `verify` in `src/governance/multisig.rs`. Test `a_repeated_signature_counts_once`. `blvm-verify-binary` uses the same `seen_keys` pattern when it counts a threshold.

`verify` still errors when the input list is shorter than `threshold` before uniqueness is applied.
