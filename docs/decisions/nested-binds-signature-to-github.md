# nested-binds-signature-to-github

Status: current
Symbols: `NestedMultisig::verify`; `find_maintainer_team`; `TeamMaintainer.github`

## Choice

A nested signature counts only when the supplied github name matches a team maintainer and the signature verifies against that maintainer's public key. An unknown github name is dropped.

## Because

`verify` takes `&[(String, Signature)]`. For each pair it calls `find_maintainer_team` on the github name. If no team lists that name, the pair is ignored. If a team is found, the pair is grouped under that team id. Later the loop looks up the maintainer on that team by the same github name and verifies the signature against that maintainer's `public_key`. A valid signature from Alice does not count when the pair names Bob. Flat `Multisig::collect_valid_signatures` tries every configured key; nested verify does not. A later agent that reused the flat "try every key" loop would let a signature count under the wrong github name, or would count a signature whose github name is not on any team. The crate docs do not describe nested verification.

## Rejected

Trying every team public key for each nested signature. Counting a valid signature whose github name is absent from every team. Matching maintainers by public key and ignoring the github string.

## Falsify

`NestedMultisig::verify` counts a signature paired with a github name that is not on the matching maintainer, or it counts a pair whose github name is on no team.

## Anchors

`NestedMultisig::verify` and `find_maintainer_team` in `src/governance/nested_multisig.rs`. `TeamMaintainer` holds `github` and `public_key`. Flat key search is `collect_valid_signatures` in `src/governance/multisig.rs`.

`find_maintainer_team` returns the first team that lists the github name.
