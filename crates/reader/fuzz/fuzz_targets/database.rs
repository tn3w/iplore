// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

#![no_main]

use std::io::{Read, Write};

use libfuzzer_sys::{fuzz_mutator, fuzz_target, fuzzer_mutate};
use lzma_rust2::{LzmaOptions, LzmaReader, LzmaWriter};
use reader::Reader;

const HEADER_START: usize = 12;
const LONGEST_HEADER: u64 = 1 << 20;
const ADDRESSES: [&str; 4] = ["1.1.1.1", "185.220.101.1", "2606:4700:4700::1111", "::1"];

fuzz_target!(|data: &[u8]| {
    let Ok(reader) = Reader::from_bytes(data.to_vec()) else { return };
    for address in ADDRESSES {
        let _ = reader.lookup(address);
        let _ = reader.lookup_json(address);
    }
});

// The header is compressed, so changes to its bytes would hardly ever leave valid JSON.
fuzz_mutator!(|data: &mut [u8], size: usize, max_size: usize, seed: u32| {
    if seed.is_multiple_of(2) {
        return fuzzer_mutate(data, size, max_size);
    }
    match with_changed_header(&data[..size]) {
        Some(changed) if changed.len() <= max_size => {
            data[..changed.len()].copy_from_slice(&changed);
            changed.len()
        }
        _ => fuzzer_mutate(data, size, max_size),
    }
});

fn with_changed_header(file: &[u8]) -> Option<Vec<u8>> {
    let length = u32::from_le_bytes(file.get(8..HEADER_START)?.try_into().ok()?);
    let data_start = HEADER_START.checked_add(length as usize)?;
    let compressed = file.get(HEADER_START..data_start)?;

    let mut header = Vec::new();
    let unpacked = LzmaReader::new(compressed, u64::MAX, 3, 0, 0, 1 << 20, None).ok()?;
    unpacked.take(LONGEST_HEADER).read_to_end(&mut header).ok()?;
    let length = header.len();
    header.resize(length + 64, 0);
    let changed_length = fuzzer_mutate(&mut header, length, length + 64);

    let options =
        LzmaOptions { dict_size: 1 << 20, pb: 0, ..LzmaOptions::with_preset(0) };
    let mut writer = LzmaWriter::new_no_header(Vec::new(), &options, true).ok()?;
    writer.write_all(&header[..changed_length]).ok()?;
    let packed = writer.finish().ok()?;

    let packed_length = (packed.len() as u32).to_le_bytes();
    Some([&file[..8], &packed_length, &packed, &file[data_start..]].concat())
}
