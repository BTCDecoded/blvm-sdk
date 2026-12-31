//! BIP174: Partially Signed Bitcoin Transaction (PSBT)
//!
//! Specification: https://github.com/bitcoin/bips/blob/master/bip-0174.mediawiki
//!
//! PSBT format enables multi-party transaction signing without exposing private keys.
//! Critical for hardware wallet support and transaction coordination.

use crate::governance::error::{GovernanceError, GovernanceResult};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Raw PSBT map (BIP174 key-value pairs as byte blobs).
type PsbtRawMap = HashMap<Vec<u8>, Vec<u8>>;

/// PSBT magic bytes: 0x70736274 ("psbt")
pub const PSBT_MAGIC: [u8; 4] = [0x70, 0x73, 0x62, 0x74];

/// PSBT separator: 0xff
pub const PSBT_SEPARATOR: u8 = 0xff;

/// PSBT global map key types
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PsbtGlobalKey {
    /// Unsigned transaction (required)
    UnsignedTx = 0x00,
    /// Extended public key (BIP32)
    Xpub = 0x01,
    /// Version number
    Version = 0xfb,
    /// Proprietary data
    Proprietary = 0xfc,
}

/// PSBT input map key types
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PsbtInputKey {
    /// Non-witness UTXO
    NonWitnessUtxo = 0x00,
    /// Witness UTXO
    WitnessUtxo = 0x01,
    /// Partial signature
    PartialSig = 0x02,
    /// Sighash type
    SighashType = 0x03,
    /// Redeem script
    RedeemScript = 0x04,
    /// Witness script
    WitnessScript = 0x05,
    /// BIP32 derivation path
    Bip32Derivation = 0x06,
    /// Final script sig
    FinalScriptSig = 0x07,
    /// Final script witness
    FinalScriptWitness = 0x08,
    /// Proprietary data
    Proprietary = 0xfc,
}

/// PSBT output map key types
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PsbtOutputKey {
    /// Redeem script
    RedeemScript = 0x00,
    /// Witness script
    WitnessScript = 0x01,
    /// BIP32 derivation path
    Bip32Derivation = 0x02,
    /// Proprietary data
    Proprietary = 0xfc,
}

/// BIP32 derivation path entry
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bip32Derivation {
    /// Public key (33 bytes compressed or 65 bytes uncompressed)
    pub pubkey: Vec<u8>,
    /// Derivation path
    pub path: Vec<u32>,
    /// Master key fingerprint (4 bytes)
    pub master_fingerprint: [u8; 4],
}

/// Partial signature entry
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartialSignature {
    /// Public key
    pub pubkey: Vec<u8>,
    /// Signature
    pub signature: Vec<u8>,
}

/// Sighash type
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SighashType {
    /// SIGHASH_ALL
    All = 0x01,
    /// SIGHASH_NONE
    None = 0x02,
    /// SIGHASH_SINGLE
    Single = 0x03,
    /// SIGHASH_ALL | SIGHASH_ANYONECANPAY
    AllAnyoneCanPay = 0x81,
    /// SIGHASH_NONE | SIGHASH_ANYONECANPAY
    NoneAnyoneCanPay = 0x82,
    /// SIGHASH_SINGLE | SIGHASH_ANYONECANPAY
    SingleAnyoneCanPay = 0x83,
}

impl SighashType {
    /// Parse sighash type from byte
    pub fn from_byte(byte: u8) -> Option<Self> {
        match byte {
            0x01 => Some(SighashType::All),
            0x02 => Some(SighashType::None),
            0x03 => Some(SighashType::Single),
            0x81 => Some(SighashType::AllAnyoneCanPay),
            0x82 => Some(SighashType::NoneAnyoneCanPay),
            0x83 => Some(SighashType::SingleAnyoneCanPay),
            _ => None,
        }
    }

    /// Get byte representation
    pub fn to_byte(self) -> u8 {
        self as u8
    }
}

/// Partially Signed Bitcoin Transaction
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartiallySignedTransaction {
    /// Global map (unsigned transaction, xpubs, etc.)
    pub global: HashMap<Vec<u8>, Vec<u8>>,
    /// Input maps (one per input)
    pub inputs: Vec<HashMap<Vec<u8>, Vec<u8>>>,
    /// Output maps (one per output)
    pub outputs: Vec<HashMap<Vec<u8>, Vec<u8>>>,
    /// Version (default: 0)
    pub version: u8,
}

impl PartiallySignedTransaction {
    /// Create a new PSBT from an unsigned transaction
    pub fn new(unsigned_tx: &[u8]) -> GovernanceResult<Self> {
        let input_count = count_tx_inputs(unsigned_tx)?;
        let output_count = count_tx_outputs(unsigned_tx)?;

        let mut global = HashMap::new();
        global.insert(vec![PsbtGlobalKey::UnsignedTx as u8], unsigned_tx.to_vec());
        global.insert(vec![PsbtGlobalKey::Version as u8], vec![0x00]); // Version 0

        Ok(PartiallySignedTransaction {
            global,
            inputs: vec![HashMap::new(); input_count],
            outputs: vec![HashMap::new(); output_count],
            version: 0,
        })
    }

    /// Add input data
    pub fn add_input_data(
        &mut self,
        input_index: usize,
        key: Vec<u8>,
        value: Vec<u8>,
    ) -> GovernanceResult<()> {
        if input_index >= self.inputs.len() {
            // Extend inputs vector if needed
            while self.inputs.len() <= input_index {
                self.inputs.push(HashMap::new());
            }
        }
        self.inputs[input_index].insert(key, value);
        Ok(())
    }

    /// Add output data
    pub fn add_output_data(
        &mut self,
        output_index: usize,
        key: Vec<u8>,
        value: Vec<u8>,
    ) -> GovernanceResult<()> {
        if output_index >= self.outputs.len() {
            // Extend outputs vector if needed
            while self.outputs.len() <= output_index {
                self.outputs.push(HashMap::new());
            }
        }
        self.outputs[output_index].insert(key, value);
        Ok(())
    }

    /// Add partial signature to an input
    pub fn add_partial_signature(
        &mut self,
        input_index: usize,
        pubkey: Vec<u8>,
        signature: Vec<u8>,
    ) -> GovernanceResult<()> {
        // Format: <pubkey_len><pubkey><sig_len><signature>
        if signature.len() > 255 {
            return Err(GovernanceError::InvalidInput(
                "Partial signature longer than 255 bytes".to_string(),
            ));
        }
        let mut key = vec![PsbtInputKey::PartialSig as u8];
        key.extend_from_slice(&pubkey);

        let mut value = Vec::with_capacity(1 + signature.len());
        value.push(signature.len() as u8);
        value.extend_from_slice(&signature);

        self.add_input_data(input_index, key, value)
    }

    /// Add BIP32 derivation path to an input
    pub fn add_bip32_derivation(
        &mut self,
        input_index: usize,
        pubkey: Vec<u8>,
        derivation: Bip32Derivation,
    ) -> GovernanceResult<()> {
        let mut key = vec![PsbtInputKey::Bip32Derivation as u8];
        key.extend_from_slice(&pubkey);

        // Serialize derivation: <master_fp(4)><path_len><path>
        if derivation.path.len() > 255 {
            return Err(GovernanceError::InvalidInput(
                "BIP32 derivation path longer than 255 indexes".to_string(),
            ));
        }
        let mut value = Vec::new();
        value.extend_from_slice(&derivation.master_fingerprint);
        value.push(derivation.path.len() as u8);
        for &index in &derivation.path {
            value.extend_from_slice(&index.to_be_bytes());
        }

        self.add_input_data(input_index, key, value)
    }

    /// Set sighash type for an input
    pub fn set_sighash_type(
        &mut self,
        input_index: usize,
        sighash_type: SighashType,
    ) -> GovernanceResult<()> {
        let key = vec![PsbtInputKey::SighashType as u8];
        let value = vec![sighash_type.to_byte()];
        self.add_input_data(input_index, key, value)
    }

    /// Check if PSBT is finalized (all inputs have final script sig/witness)
    pub fn is_finalized(&self) -> bool {
        let unsigned_tx_key = vec![PsbtGlobalKey::UnsignedTx as u8];
        let Some(unsigned_tx) = self.global.get(&unsigned_tx_key) else {
            return false;
        };
        let Ok(input_count) = count_tx_inputs(unsigned_tx) else {
            return false;
        };
        if self.inputs.len() != input_count {
            return false;
        }
        for input_map in &self.inputs {
            let has_final_sig = input_map.contains_key(&vec![PsbtInputKey::FinalScriptSig as u8]);
            let has_final_witness =
                input_map.contains_key(&vec![PsbtInputKey::FinalScriptWitness as u8]);

            if !has_final_sig && !has_final_witness {
                return false;
            }
        }
        true
    }

    /// Extract final transaction (throws error if not finalized)
    pub fn extract_transaction(&self) -> GovernanceResult<Vec<u8>> {
        if !self.is_finalized() {
            return Err(GovernanceError::InvalidInput(
                "PSBT is not finalized".to_string(),
            ));
        }

        let unsigned_tx_key = vec![PsbtGlobalKey::UnsignedTx as u8];
        let unsigned_tx = self.global.get(&unsigned_tx_key).ok_or_else(|| {
            GovernanceError::InvalidInput("Missing unsigned transaction".to_string())
        })?;

        extract_finalized_transaction(unsigned_tx, &self.inputs)
    }

    /// Serialize PSBT to bytes
    pub fn serialize(&self) -> GovernanceResult<Vec<u8>> {
        let mut result = Vec::new();

        // Magic bytes
        result.extend_from_slice(&PSBT_MAGIC);
        result.push(PSBT_SEPARATOR);

        // Global map
        serialize_map(&mut result, &self.global)?;

        // Separator between global and inputs
        result.push(PSBT_SEPARATOR);

        // Input maps
        for input_map in &self.inputs {
            serialize_map(&mut result, input_map)?;
            result.push(PSBT_SEPARATOR);
        }

        // Output maps
        for output_map in &self.outputs {
            serialize_map(&mut result, output_map)?;
            result.push(PSBT_SEPARATOR);
        }

        Ok(result)
    }

    /// Deserialize PSBT from bytes
    pub fn deserialize(data: &[u8]) -> GovernanceResult<Self> {
        if data.len() < 5 || data[..4] != PSBT_MAGIC || data[4] != PSBT_SEPARATOR {
            return Err(GovernanceError::InvalidInput(
                "Invalid PSBT magic bytes".to_string(),
            ));
        }

        let mut offset = 5;

        // Parse global map
        let (global, new_offset) = deserialize_map(&data[offset..])?;
        offset = checked_end(offset, new_offset, data.len())?;

        // Skip separator
        if offset >= data.len() || data[offset] != PSBT_SEPARATOR {
            return Err(GovernanceError::InvalidInput(
                "Missing separator after global map".to_string(),
            ));
        }
        offset += 1;

        let unsigned_tx_key = vec![PsbtGlobalKey::UnsignedTx as u8];
        let unsigned_tx = global.get(&unsigned_tx_key).ok_or_else(|| {
            GovernanceError::InvalidInput("Missing unsigned transaction in PSBT".to_string())
        })?;
        let input_count = count_tx_inputs(unsigned_tx)?;
        let output_count = count_tx_outputs(unsigned_tx)?;
        cap_tx_count(input_count, unsigned_tx.len(), "input")?;
        cap_tx_count(output_count, unsigned_tx.len(), "output")?;

        let mut inputs = Vec::with_capacity(input_count);
        for _ in 0..input_count {
            let (input_map, new_offset) = deserialize_map(&data[offset..])?;
            inputs.push(input_map);
            offset = checked_end(offset, new_offset, data.len())?;
            if offset >= data.len() || data[offset] != PSBT_SEPARATOR {
                return Err(GovernanceError::InvalidInput(
                    "Missing separator after PSBT input map".to_string(),
                ));
            }
            offset += 1;
        }

        let mut outputs = Vec::with_capacity(output_count);
        for _ in 0..output_count {
            let (output_map, new_offset) = deserialize_map(&data[offset..])?;
            outputs.push(output_map);
            offset = checked_end(offset, new_offset, data.len())?;
            if offset < data.len() && data[offset] == PSBT_SEPARATOR {
                offset += 1;
            }
        }

        // Extract version
        let version_key = vec![PsbtGlobalKey::Version as u8];
        let version = global
            .get(&version_key)
            .and_then(|v| v.first().copied())
            .unwrap_or(0);

        Ok(PartiallySignedTransaction {
            global,
            inputs,
            outputs,
            version,
        })
    }
}

/// Serialize a key-value map (CompactSize encoding)
fn serialize_map(result: &mut Vec<u8>, map: &HashMap<Vec<u8>, Vec<u8>>) -> GovernanceResult<()> {
    for (key, value) in map {
        // Key length (compact size)
        write_compact_size(result, key.len())?;
        result.extend_from_slice(key);

        // Value length (compact size)
        write_compact_size(result, value.len())?;
        result.extend_from_slice(value);
    }

    // End marker: 0x00
    result.push(0x00);

    Ok(())
}

const MAX_PSBT_KEY_LEN: usize = 520;
const MAX_PSBT_VALUE_LEN: usize = 520_000;
const MAX_TX_COUNT: usize = 100_000;
const MAX_WITNESS_ITEMS: usize = 100_000;

fn overflow_err() -> GovernanceError {
    GovernanceError::InvalidInput("PSBT offset overflow".to_string())
}

fn checked_end(offset: usize, add: usize, len: usize) -> GovernanceResult<usize> {
    let end = offset.checked_add(add).ok_or_else(overflow_err)?;
    if end > len {
        return Err(GovernanceError::InvalidInput(
            "PSBT data truncated".to_string(),
        ));
    }
    Ok(end)
}

fn cap_tx_count(count: usize, remaining: usize, label: &str) -> GovernanceResult<()> {
    if count > MAX_TX_COUNT || count > remaining {
        return Err(GovernanceError::InvalidInput(format!(
            "PSBT {label} count {count} exceeds limit"
        )));
    }
    Ok(())
}

/// Deserialize a key-value map
fn deserialize_map(data: &[u8]) -> GovernanceResult<(PsbtRawMap, usize)> {
    let mut map = HashMap::new();
    let mut offset = 0;
    let mut terminated = false;

    while offset < data.len() {
        // Check for end marker
        if data[offset] == 0x00 {
            offset += 1;
            terminated = true;
            break;
        }

        // Read key (S-013: BIP174-style limits to prevent OOM)
        let (key_len, len_offset) = read_compact_size(&data[offset..])?;
        offset = checked_end(offset, len_offset, data.len())?;
        if key_len > MAX_PSBT_KEY_LEN {
            return Err(GovernanceError::InvalidInput(format!(
                "PSBT key too long: {key_len} bytes (max: {MAX_PSBT_KEY_LEN})"
            )));
        }

        let key_end = checked_end(offset, key_len, data.len())
            .map_err(|_| GovernanceError::InvalidInput("Invalid key length".to_string()))?;
        let key = data[offset..key_end].to_vec();
        offset = key_end;

        // Read value
        let (value_len, len_offset) = read_compact_size(&data[offset..])?;
        offset = checked_end(offset, len_offset, data.len())?;
        if value_len > MAX_PSBT_VALUE_LEN {
            return Err(GovernanceError::InvalidInput(format!(
                "PSBT value too long: {value_len} bytes (max: {MAX_PSBT_VALUE_LEN})"
            )));
        }

        let value_end = checked_end(offset, value_len, data.len())
            .map_err(|_| GovernanceError::InvalidInput("Invalid value length".to_string()))?;
        let value = data[offset..value_end].to_vec();
        offset = value_end;

        if map.contains_key(&key) {
            return Err(GovernanceError::InvalidInput(
                "Duplicate PSBT map key".to_string(),
            ));
        }
        map.insert(key, value);
    }

    if !terminated {
        return Err(GovernanceError::InvalidInput(
            "PSBT map missing 0x00 terminator".to_string(),
        ));
    }

    Ok((map, offset))
}

/// Write compact size (VarInt encoding)
fn write_compact_size(result: &mut Vec<u8>, size: usize) -> GovernanceResult<()> {
    if size < 0xfd {
        result.push(size as u8);
    } else if size <= 0xffff {
        result.push(0xfd);
        result.extend_from_slice(&(size as u16).to_le_bytes());
    } else if size <= 0xffffffff {
        result.push(0xfe);
        result.extend_from_slice(&(size as u32).to_le_bytes());
    } else {
        result.push(0xff);
        result.extend_from_slice(&(size as u64).to_le_bytes());
    }
    Ok(())
}

/// Read compact size (VarInt decoding)
fn read_compact_size(data: &[u8]) -> GovernanceResult<(usize, usize)> {
    if data.is_empty() {
        return Err(GovernanceError::InvalidInput(
            "Unexpected end of data".to_string(),
        ));
    }

    match data[0] {
        n if n < 0xfd => Ok((n as usize, 1)),
        0xfd => {
            if data.len() < 3 {
                return Err(GovernanceError::InvalidInput(
                    "Invalid compact size".to_string(),
                ));
            }
            let value = u16::from_le_bytes([data[1], data[2]]) as usize;
            Ok((value, 3))
        }
        0xfe => {
            if data.len() < 5 {
                return Err(GovernanceError::InvalidInput(
                    "Invalid compact size".to_string(),
                ));
            }
            let value = u32::from_le_bytes([data[1], data[2], data[3], data[4]]) as usize;
            Ok((value, 5))
        }
        0xff => {
            if data.len() < 9 {
                return Err(GovernanceError::InvalidInput(
                    "Invalid compact size".to_string(),
                ));
            }
            let raw = u64::from_le_bytes([
                data[1], data[2], data[3], data[4], data[5], data[6], data[7], data[8],
            ]);
            let value = usize::try_from(raw).map_err(|_| {
                GovernanceError::InvalidInput("Compact size does not fit in usize".to_string())
            })?;
            Ok((value, 9))
        }
        _ => Err(GovernanceError::InvalidInput(
            "Invalid compact size marker".to_string(),
        )),
    }
}

struct ParsedUnsignedTx {
    version: [u8; 4],
    inputs: Vec<[u8; 36]>,
    input_sequences: Vec<[u8; 4]>,
    outputs: Vec<([u8; 8], Vec<u8>)>,
    locktime: [u8; 4],
}

fn count_tx_inputs(unsigned: &[u8]) -> GovernanceResult<usize> {
    if unsigned.len() < 5 {
        return Err(GovernanceError::InvalidInput(
            "Unsigned transaction too short".to_string(),
        ));
    }
    let (count, _) = read_compact_size(&unsigned[4..])?;
    cap_tx_count(count, unsigned.len(), "input")?;
    Ok(count)
}

fn count_tx_outputs(unsigned: &[u8]) -> GovernanceResult<usize> {
    if unsigned.len() < 5 {
        return Err(GovernanceError::InvalidInput(
            "Unsigned transaction too short".to_string(),
        ));
    }
    let mut offset = 4;
    let (input_count, len) = read_compact_size(&unsigned[offset..])?;
    cap_tx_count(input_count, unsigned.len(), "input")?;
    offset = checked_end(offset, len, unsigned.len())?;
    for _ in 0..input_count {
        offset = checked_end(offset, 36, unsigned.len()).map_err(|_| {
            GovernanceError::InvalidInput(
                "Truncated transaction input while counting outputs".to_string(),
            )
        })?;
        let (script_len, len) = read_compact_size(&unsigned[offset..])?;
        offset = checked_end(offset, len, unsigned.len())?;
        let script_end = offset
            .checked_add(script_len)
            .and_then(|n| n.checked_add(4))
            .ok_or_else(overflow_err)?;
        if script_end > unsigned.len() {
            return Err(GovernanceError::InvalidInput(
                "Truncated transaction input script while counting outputs".to_string(),
            ));
        }
        offset = script_end;
    }
    let (output_count, _) = read_compact_size(&unsigned[offset..])?;
    cap_tx_count(output_count, unsigned.len(), "output")?;
    Ok(output_count)
}

fn parse_unsigned_tx(unsigned: &[u8]) -> GovernanceResult<ParsedUnsignedTx> {
    if unsigned.len() < 8 {
        return Err(GovernanceError::InvalidInput(
            "Unsigned transaction too short".to_string(),
        ));
    }
    let version: [u8; 4] = unsigned[0..4]
        .try_into()
        .map_err(|_| GovernanceError::InvalidInput("Invalid version".to_string()))?;
    let mut offset = 4;
    let (input_count, len) = read_compact_size(&unsigned[offset..])?;
    cap_tx_count(input_count, unsigned.len(), "input")?;
    offset = checked_end(offset, len, unsigned.len())?;

    let mut inputs = Vec::with_capacity(input_count);
    let mut input_sequences = Vec::with_capacity(input_count);
    for _ in 0..input_count {
        let prevout_end = checked_end(offset, 36, unsigned.len()).map_err(|_| {
            GovernanceError::InvalidInput("Truncated transaction input prevout".to_string())
        })?;
        let mut prevout = [0u8; 36];
        prevout.copy_from_slice(&unsigned[offset..prevout_end]);
        offset = prevout_end;

        let (script_len, len) = read_compact_size(&unsigned[offset..])?;
        offset = checked_end(offset, len, unsigned.len())?;
        let script_end = offset.checked_add(script_len).ok_or_else(overflow_err)?;
        let seq_end = script_end.checked_add(4).ok_or_else(overflow_err)?;
        if seq_end > unsigned.len() {
            return Err(GovernanceError::InvalidInput(
                "Truncated transaction input script".to_string(),
            ));
        }
        offset = script_end;

        let mut sequence = [0u8; 4];
        sequence.copy_from_slice(&unsigned[offset..seq_end]);
        offset = seq_end;
        inputs.push(prevout);
        input_sequences.push(sequence);
    }

    let (output_count, len) = read_compact_size(&unsigned[offset..])?;
    cap_tx_count(output_count, unsigned.len(), "output")?;
    offset = checked_end(offset, len, unsigned.len())?;
    let mut outputs = Vec::with_capacity(output_count);
    for _ in 0..output_count {
        let value_end = checked_end(offset, 8, unsigned.len()).map_err(|_| {
            GovernanceError::InvalidInput("Truncated transaction output value".to_string())
        })?;
        let mut value = [0u8; 8];
        value.copy_from_slice(&unsigned[offset..value_end]);
        offset = value_end;

        let (script_len, len) = read_compact_size(&unsigned[offset..])?;
        offset = checked_end(offset, len, unsigned.len())?;
        let script_end = checked_end(offset, script_len, unsigned.len()).map_err(|_| {
            GovernanceError::InvalidInput("Truncated transaction output script".to_string())
        })?;
        let script = unsigned[offset..script_end].to_vec();
        offset = script_end;
        outputs.push((value, script));
    }

    if checked_end(offset, 4, unsigned.len()).is_err() {
        return Err(GovernanceError::InvalidInput(
            "Truncated transaction locktime".to_string(),
        ));
    }
    let locktime: [u8; 4] = unsigned[offset..offset + 4]
        .try_into()
        .map_err(|_| GovernanceError::InvalidInput("Invalid locktime".to_string()))?;

    Ok(ParsedUnsignedTx {
        version,
        inputs,
        input_sequences,
        outputs,
        locktime,
    })
}

fn decode_final_witness_stack(data: &[u8]) -> GovernanceResult<Vec<Vec<u8>>> {
    let (count, len) = read_compact_size(data)?;
    if count > MAX_WITNESS_ITEMS || count > data.len() {
        return Err(GovernanceError::InvalidInput(format!(
            "Final script witness count {count} exceeds limit"
        )));
    }
    let mut offset = checked_end(0, len, data.len())?;
    let mut stack = Vec::with_capacity(count);
    for _ in 0..count {
        let (item_len, len2) = read_compact_size(&data[offset..])?;
        offset = checked_end(offset, len2, data.len())?;
        let item_end = checked_end(offset, item_len, data.len()).map_err(|_| {
            GovernanceError::InvalidInput("Truncated final script witness stack".to_string())
        })?;
        stack.push(data[offset..item_end].to_vec());
        offset = item_end;
    }
    Ok(stack)
}

fn serialize_legacy_tx(
    parsed: &ParsedUnsignedTx,
    script_sigs: &[Vec<u8>],
) -> GovernanceResult<Vec<u8>> {
    if script_sigs.len() != parsed.inputs.len() {
        return Err(GovernanceError::InvalidInput(
            "Final scriptSig count mismatch".to_string(),
        ));
    }
    let mut out = Vec::new();
    out.extend_from_slice(&parsed.version);
    write_compact_size(&mut out, parsed.inputs.len())?;
    for (i, prevout) in parsed.inputs.iter().enumerate() {
        out.extend_from_slice(prevout);
        write_compact_size(&mut out, script_sigs[i].len())?;
        out.extend_from_slice(&script_sigs[i]);
        out.extend_from_slice(&parsed.input_sequences[i]);
    }
    write_compact_size(&mut out, parsed.outputs.len())?;
    for (value, script) in &parsed.outputs {
        out.extend_from_slice(value);
        write_compact_size(&mut out, script.len())?;
        out.extend_from_slice(script);
    }
    out.extend_from_slice(&parsed.locktime);
    Ok(out)
}

fn serialize_segwit_tx(
    parsed: &ParsedUnsignedTx,
    script_sigs: &[Vec<u8>],
    witnesses: &[Vec<Vec<u8>>],
) -> GovernanceResult<Vec<u8>> {
    if script_sigs.len() != parsed.inputs.len() || witnesses.len() != parsed.inputs.len() {
        return Err(GovernanceError::InvalidInput(
            "Final script/witness count mismatch".to_string(),
        ));
    }
    let mut out = Vec::new();
    out.extend_from_slice(&parsed.version);
    out.push(0x00);
    out.push(0x01);
    write_compact_size(&mut out, parsed.inputs.len())?;
    for (i, prevout) in parsed.inputs.iter().enumerate() {
        out.extend_from_slice(prevout);
        write_compact_size(&mut out, script_sigs[i].len())?;
        out.extend_from_slice(&script_sigs[i]);
        out.extend_from_slice(&parsed.input_sequences[i]);
    }
    write_compact_size(&mut out, parsed.outputs.len())?;
    for (value, script) in &parsed.outputs {
        out.extend_from_slice(value);
        write_compact_size(&mut out, script.len())?;
        out.extend_from_slice(script);
    }
    for stack in witnesses {
        write_compact_size(&mut out, stack.len())?;
        for item in stack {
            write_compact_size(&mut out, item.len())?;
            out.extend_from_slice(item);
        }
    }
    out.extend_from_slice(&parsed.locktime);
    Ok(out)
}

fn extract_finalized_transaction(
    unsigned: &[u8],
    input_maps: &[PsbtRawMap],
) -> GovernanceResult<Vec<u8>> {
    let parsed = parse_unsigned_tx(unsigned)?;
    if input_maps.len() != parsed.inputs.len() {
        return Err(GovernanceError::InvalidInput(
            "PSBT input map count does not match unsigned transaction".to_string(),
        ));
    }

    let final_sig_key = vec![PsbtInputKey::FinalScriptSig as u8];
    let final_wit_key = vec![PsbtInputKey::FinalScriptWitness as u8];
    let mut script_sigs = Vec::with_capacity(input_maps.len());
    let mut witnesses = Vec::with_capacity(input_maps.len());
    let mut has_witness = false;

    for input_map in input_maps {
        script_sigs.push(input_map.get(&final_sig_key).cloned().unwrap_or_default());
        let stack = if let Some(raw) = input_map.get(&final_wit_key) {
            has_witness = true;
            decode_final_witness_stack(raw)?
        } else {
            Vec::new()
        };
        witnesses.push(stack);
    }

    if has_witness {
        serialize_segwit_tx(&parsed, &script_sigs, &witnesses)
    } else {
        serialize_legacy_tx(&parsed, &script_sigs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mock_unsigned_tx() -> Vec<u8> {
        let mut tx = vec![
            0x01, 0x00, 0x00, 0x00, // version
            0x01, // input count
        ];
        tx.extend_from_slice(&[0u8; 32]); // prevout hash
        tx.extend_from_slice(&[0xff, 0xff, 0xff, 0xff]); // prevout index
        tx.push(0x00); // scriptSig length
        tx.extend_from_slice(&[0xff, 0xff, 0xff, 0xff]); // sequence
        tx.push(0x01); // output count
        tx.extend_from_slice(&[0u8; 8]); // value
        tx.push(0x00); // scriptPubKey length
        tx.extend_from_slice(&[0u8; 4]); // locktime
        tx
    }

    #[test]
    fn test_psbt_creation() {
        let unsigned_tx = mock_unsigned_tx();
        let psbt = PartiallySignedTransaction::new(&unsigned_tx).unwrap();

        assert_eq!(psbt.version, 0);
        assert_eq!(psbt.inputs.len(), 1);
        assert_eq!(psbt.outputs.len(), 1);
        assert!(
            psbt.global
                .contains_key(&vec![PsbtGlobalKey::UnsignedTx as u8])
        );
    }

    #[test]
    fn test_serialize_deserialize() {
        let unsigned_tx = mock_unsigned_tx();
        let mut psbt = PartiallySignedTransaction::new(&unsigned_tx).unwrap();

        // Add some data
        psbt.add_partial_signature(0, vec![0x02; 33], vec![0x30; 72])
            .unwrap();

        let serialized = psbt.serialize().unwrap();
        let deserialized = PartiallySignedTransaction::deserialize(&serialized).unwrap();

        assert_eq!(psbt.global, deserialized.global);
    }

    #[test]
    fn test_compact_size_encoding() {
        let mut result = Vec::new();
        write_compact_size(&mut result, 253).unwrap();
        assert_eq!(result[0], 0xfd);

        let (value, offset) = read_compact_size(&result).unwrap();
        assert_eq!(value, 253);
        assert_eq!(offset, 3);
    }

    #[test]
    fn huge_witness_count_returns_err() {
        let raw = {
            let mut data = Vec::new();
            // compact size 0xfe + u32::MAX
            data.push(0xfe);
            data.extend_from_slice(&u32::MAX.to_le_bytes());
            data
        };
        let err = decode_final_witness_stack(&raw).unwrap_err();
        assert!(err.to_string().contains("exceeds limit"));
    }

    #[test]
    fn overflowing_script_len_returns_err() {
        let mut unsigned = vec![0x01, 0x00, 0x00, 0x00, 0x01];
        unsigned.extend_from_slice(&[0u8; 36]);
        unsigned.push(0xfe);
        unsigned.extend_from_slice(&u32::MAX.to_le_bytes());
        unsigned.extend_from_slice(&[0u8; 4]);
        let err = count_tx_outputs(&unsigned).unwrap_err();
        assert!(
            err.to_string().contains("overflow") || err.to_string().contains("Truncated"),
            "{err}"
        );
    }

    #[test]
    fn duplicate_map_keys_fail() {
        let mut data = Vec::new();
        data.extend_from_slice(&[0x01, 0x00, 0x01, 0x01]);
        data.extend_from_slice(&[0x01, 0x00, 0x01, 0x02]);
        data.push(0x00);
        let err = deserialize_map(&data).unwrap_err();
        assert!(err.to_string().contains("Duplicate"));
    }

    #[test]
    fn truncated_map_without_terminator_fails() {
        let data = [0x01, 0x00, 0x01, 0x01];
        let err = deserialize_map(&data).unwrap_err();
        assert!(err.to_string().contains("terminator"));
    }
}
