# sign-message-hashes-raw-bytes

Status: current
Symbols: `sign_message`; `verify_signature`; `verify_hash`; `Signature`

## Choice

`sign_message` SHA256-hashes the caller’s message bytes and signs that digest with RFC 6979 compact ECDSA. It does not wrap the bytes in the Bitcoin Signed Message prefix.

## Because

`sign_message` computes `sha2::Sha256::digest(message)` and passes those 32 bytes to `ecdsa_sign_compact_rfc6979`. `verify_signature` hashes the same way and calls `ecdsa_sig_verify`, which rejects a high-S signature. There is no `"\x18Bitcoin Signed Message:\n"` prefix and no second SHA256. `GovernanceMessage::to_signing_bytes` already emits tagged strings such as `RELEASE:version:commit`. Binary signing hashes the file, then signs a colon-joined tag string through this same function. README and `docs/api-reference.md` say the crate uses Bitcoin message signing standards. The function body does not apply that envelope. A later agent that added the prefix, or that switched to double-SHA256, would invalidate every stored governance signature.

## Rejected

Prefixing with the Bitcoin Signed Message header before hashing. Double-SHA256 of the message. Signing the raw message bytes with no SHA256. Accepting high-S compact signatures.

## Falsify

`sign_message` hashes anything other than the raw `message` bytes, or `verify_signature` accepts a signature produced over the Bitcoin Signed Message encoding of those bytes.

## Anchors

`sign_message`, `verify_signature`, and `verify_hash` in `src/governance/signatures.rs`. `GovernanceMessage::to_signing_bytes` in `src/governance/messages.rs`. Tests `test_sign_and_verify` and `test_verify_signature_hash`.

`Signature` stores the 64-byte compact `r||s` form.
