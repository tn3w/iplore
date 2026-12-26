// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

#![no_main]

use std::net::Ipv4Addr;

use libfuzzer_sys::fuzz_target;
use reader::rdns::{Database, names};

fuzz_target!(|data: &[u8]| {
    let address = Ipv4Addr::new(185, 220, 101, 1);
    names(data, address.into());
    if let Ok(database) = Database::from_bytes(data.to_vec()) {
        let _ = database.lookup(address);
    }
});
