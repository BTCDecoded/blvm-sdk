# nested-maintainer-counts-once

Status: current
Symbols: `NestedMultisig::verify`; `seen_maintainers`; `maintainers_per_team_required`

## Choice

A nested team approval counts each maintainer once. A repeated `(github, signature)` pair from the same maintainer adds nothing.

## Because

`NestedMultisig::verify` groups entries by the team that owns the github name. For each team it walks that team's entries, verifies the signature against that maintainer's public key, and inserts the github name into `seen_maintainers`. A second valid entry for the same github is skipped. `valid_sigs` is then compared to `maintainers_per_team_required`. The test `a_repeated_maintainer_counts_once` feeds Alice's signature twice into a team that needs two maintainers and expects `maintainers_signed` of 1 and `inter_team_approved` false. A later agent that incremented on every successful verify would let one maintainer approve a team alone. This is the nested form of the flat `Multisig` uniqueness rule. The crate docs do not describe nested verification.

## Rejected

Counting every valid nested signature in the input list. Treating two copies of one maintainer's signature as two team approvals. Requiring the caller to deduplicate github names before `verify`.

## Falsify

`NestedMultisig::verify` reports `maintainers_signed` of 2 for two copies of one valid maintainer signature, or a team that requires two maintainers is approved by one repeated signer.

## Anchors

`NestedMultisig::verify` in `src/governance/nested_multisig.rs`. Test `a_repeated_maintainer_counts_once`. Flat uniqueness is `docs/decisions/multisig-counts-each-key-once.md`.

The github name is the uniqueness key, not the signature bytes.
