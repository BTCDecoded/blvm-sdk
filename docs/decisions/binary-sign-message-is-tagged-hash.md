# binary-sign-message-is-tagged-hash

Status: current
Symbols: `sign_binary`; `sign_bundle`; `sign_checksums`; `blvm-verify-binary`

## Choice

`blvm-sign-binary` signs a colon-joined tag string that includes the file’s SHA256 hex digest. It does not sign the raw file bytes.

## Because

`sign_binary` hashes the file, then builds `binary:{binary_type}:{file_hash}` and appends `version` and `commit` when those flags are present. `sign_bundle` builds `bundle:{file_hash}` and appends optional source, build-config, and spec hashes. `sign_checksums` builds `checksums:{file_hash}` and appends `version` when present. Each string is passed to `sign_message`, which SHA256s those ASCII bytes again. `blvm-verify-binary` rebuilds the same parts from the file on disk and the same flags. A later agent that signed the file bytes, or that signed only the hex digest, would not match existing signature files. `docs/BINARY_SIGNING.md` says signatures verify SHA256 hashes of targets and does not record this tagged payload.

## Rejected

Signing the raw file contents. Signing only the hex digest with no `binary` / `bundle` / `checksums` tag. Putting version and commit only in the JSON metadata and leaving them out of the signed string.

## Falsify

`sign_binary` passes the file bytes or the bare hex digest to `sign_message`, or `blvm-verify-binary` rebuilds a different colon-joined string for the same file and flags.

## Anchors

`sign_binary`, `sign_bundle`, and `sign_checksums` in `src/bin/blvm-sign-binary.rs`. Message rebuild in `src/bin/blvm-verify-binary.rs`. `sign_message` in `src/governance/signatures.rs`.

Optional fields are omitted from the signed string when the matching flag is absent.
