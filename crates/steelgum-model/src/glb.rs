//! The two chunks of a binary glTF file, for edits that keep the rest of it.

use serde_json::Value;

use crate::{ModelError, Result};
use steelgum_platform::error_chain::ErrorChain;

const MAGIC: &[u8; 4] = b"glTF";
const JSON: &[u8; 4] = b"JSON";
const BIN: &[u8; 4] = b"BIN\0";

/// A GLB's JSON document and its binary chunk.
pub(crate) struct Glb {
    pub(crate) document: Value,
    pub(crate) binary: Vec<u8>,
}

impl Glb {
    pub(crate) fn parse(bytes: &[u8]) -> Result<Self> {
        let word = |at: usize| -> Result<u32> {
            bytes
                .get(at..at + 4)
                .and_then(|slice| <[u8; 4]>::try_from(slice).ok())
                .map(u32::from_le_bytes)
                .ok_or_else(|| ModelError::invalid("the GLB is truncated"))
        };
        if bytes.get(..4) != Some(MAGIC) {
            return Err(ModelError::invalid(
                "not a binary glTF (.glb) file; rebuilding a skeleton reads and writes GLB",
            ));
        }
        if word(4)? != 2 {
            return Err(ModelError::invalid("only glTF 2.0 GLB files are supported"));
        }
        let mut document = None;
        let mut binary = Vec::new();
        let mut at = 12;
        while at + 8 <= bytes.len() {
            let length = word(at)? as usize;
            let kind = &bytes[at + 4..at + 8];
            let body = bytes
                .get(at + 8..at + 8 + length)
                .ok_or_else(|| ModelError::invalid("a GLB chunk runs past the end of the file"))?;
            if kind == JSON {
                document = Some(serde_json::from_slice(body).map_err(|error| {
                    ModelError::invalid(format!(
                        "the GLB's JSON chunk is invalid: {}",
                        ErrorChain(&error)
                    ))
                })?);
            } else if kind == BIN {
                binary = body.to_vec();
            }
            at += 8 + length;
        }
        Ok(Self {
            document: document.ok_or_else(|| ModelError::invalid("the GLB has no JSON chunk"))?,
            binary,
        })
    }

    /// Append `bytes` to the binary chunk, 4-byte aligned, and return their offset.
    pub(crate) fn append(&mut self, bytes: &[u8]) -> usize {
        while !self.binary.len().is_multiple_of(4) {
            self.binary.push(0);
        }
        let offset = self.binary.len();
        self.binary.extend_from_slice(bytes);
        offset
    }

    pub(crate) fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut text = serde_json::to_vec(&self.document).map_err(|error| {
            ModelError::invalid(format!(
                "could not write the GLB JSON: {}",
                ErrorChain(&error)
            ))
        })?;
        while text.len() % 4 != 0 {
            text.push(b' ');
        }
        let mut binary = self.binary.clone();
        while !binary.len().is_multiple_of(4) {
            binary.push(0);
        }
        let chunk = |bytes: &[u8]| 8 + bytes.len();
        let total = 12 + chunk(&text) + if binary.is_empty() { 0 } else { chunk(&binary) };
        let mut glb = Vec::with_capacity(total);
        glb.extend_from_slice(MAGIC);
        glb.extend_from_slice(&2u32.to_le_bytes());
        glb.extend_from_slice(&(total as u32).to_le_bytes());
        glb.extend_from_slice(&(text.len() as u32).to_le_bytes());
        glb.extend_from_slice(JSON);
        glb.extend_from_slice(&text);
        if !binary.is_empty() {
            glb.extend_from_slice(&(binary.len() as u32).to_le_bytes());
            glb.extend_from_slice(BIN);
            glb.extend_from_slice(&binary);
        }
        Ok(glb)
    }
}
