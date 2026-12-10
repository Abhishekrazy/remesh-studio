// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Abhishek Razy
// This program is free software: you can redistribute it and/or modify it under
// the terms of the GNU General Public License as published by the Free Software
// Foundation, either version 3 of the License, or (at your option) any later
// version. See LICENSE for the full text.
//! Tiny ZIP reader (stored + deflate), enough for USDZ archives.

use std::io::Read;

pub fn extract<F>(archive: &[u8], predicate: F) -> Result<Option<(String, Vec<u8>)>, String>
where
    F: Fn(&str) -> bool,
{
    let eocd = find_eocd(archive).ok_or("Not a ZIP archive (no end-of-central-directory)")?;
    let entries = u16::from_le_bytes(
        archive[eocd + 10..eocd + 12]
            .try_into()
            .map_err(|_| "Truncated ZIP")?,
    ) as usize;
    let directory_offset = u32::from_le_bytes(
        archive[eocd + 16..eocd + 20]
            .try_into()
            .map_err(|_| "Truncated ZIP")?,
    ) as usize;

    let mut cursor = directory_offset;
    for _ in 0..entries {
        if cursor + 46 > archive.len() || &archive[cursor..cursor + 4] != b"PK\x01\x02" {
            return Err("Corrupt ZIP central directory".to_string());
        }
        let method = u16::from_le_bytes(archive[cursor + 10..cursor + 12].try_into().unwrap());
        let compressed_size =
            u32::from_le_bytes(archive[cursor + 20..cursor + 24].try_into().unwrap()) as usize;
        let name_length =
            u16::from_le_bytes(archive[cursor + 28..cursor + 30].try_into().unwrap()) as usize;
        let extra_length =
            u16::from_le_bytes(archive[cursor + 30..cursor + 32].try_into().unwrap()) as usize;
        let comment_length =
            u16::from_le_bytes(archive[cursor + 32..cursor + 34].try_into().unwrap()) as usize;
        let local_offset =
            u32::from_le_bytes(archive[cursor + 42..cursor + 46].try_into().unwrap()) as usize;

        if cursor + 46 + name_length > archive.len() {
            return Err("Corrupt ZIP entry name".to_string());
        }
        let name =
            String::from_utf8_lossy(&archive[cursor + 46..cursor + 46 + name_length]).to_string();

        if predicate(&name) {
            let data = read_entry(archive, local_offset, method, compressed_size)?;
            return Ok(Some((name, data)));
        }

        cursor += 46 + name_length + extra_length + comment_length;
    }
    Ok(None)
}

fn read_entry(
    archive: &[u8],
    local_offset: usize,
    method: u16,
    compressed_size: usize,
) -> Result<Vec<u8>, String> {
    if local_offset + 30 > archive.len()
        || &archive[local_offset..local_offset + 4] != b"PK\x03\x04"
    {
        return Err("Corrupt ZIP local header".to_string());
    }
    let name_length = u16::from_le_bytes(
        archive[local_offset + 26..local_offset + 28]
            .try_into()
            .unwrap(),
    ) as usize;
    let extra_length = u16::from_le_bytes(
        archive[local_offset + 28..local_offset + 30]
            .try_into()
            .unwrap(),
    ) as usize;
    let start = local_offset + 30 + name_length + extra_length;
    let end = start
        .checked_add(compressed_size)
        .ok_or("ZIP entry overflow")?;
    if end > archive.len() {
        return Err("Truncated ZIP entry".to_string());
    }
    let payload = &archive[start..end];

    match method {
        0 => Ok(payload.to_vec()),
        8 => {
            let mut decoder = flate2::read::DeflateDecoder::new(payload);
            let mut output = Vec::new();
            decoder
                .read_to_end(&mut output)
                .map_err(|e| format!("ZIP deflate error: {e}"))?;
            Ok(output)
        }
        other => Err(format!("Unsupported ZIP compression method {other}")),
    }
}

fn find_eocd(archive: &[u8]) -> Option<usize> {
    if archive.len() < 22 {
        return None;
    }
    let start = archive.len().saturating_sub(65_557);
    (start..=archive.len() - 22)
        .rev()
        .find(|offset| &archive[*offset..*offset + 4] == b"PK\x05\x06")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn extracts_usda_from_usdz() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("tools")
            .join("test-assets")
            .join("cube.usdz");
        let bytes = std::fs::read(&path).expect("cube.usdz");
        let entry = extract(&bytes, |name| name.ends_with(".usda"))
            .expect("archive readable")
            .expect("usda entry present");
        assert!(entry.0.ends_with(".usda"));
        let text = String::from_utf8_lossy(&entry.1);
        assert!(text.contains("def Mesh"));
    }
}
