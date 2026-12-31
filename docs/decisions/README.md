# Decisions

| Slug | Choice | Symbols |
|------|--------|---------|
| sign-message-hashes-raw-bytes | Governance signatures hash the raw message bytes, with no Bitcoin Signed Message prefix | `sign_message`; `verify_signature` |
| multisig-counts-each-key-once | A threshold counts distinct public keys; a repeated signature adds nothing | `collect_valid_signatures`; `Multisig::verify` |
| binary-sign-message-is-tagged-hash | Binary signing signs a colon-joined tag string that includes the file hash | `sign_binary`; `blvm-verify-binary` |
| TIMERS.md | The 30 s `sdk.tick` timer is fixed-rate with overlap skip | `sdk_tick_spec` |
| nested-maintainer-counts-once | A nested team counts each maintainer public key once | `NestedMultisig::verify`; `seen_maintainers` |
| nested-counts-maintainers-from-approved-teams | `maintainers_approved` sums only teams that met the per-team threshold | `maintainers_approved`; `team_approved` |
| nested-binds-signature-to-github | A nested signature counts only for the named maintainer's key | `find_maintainer_team`; `TeamMaintainer.github` |
