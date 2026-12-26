// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::fs::File;
use std::io::{self, Write};

use serde_json::{Value, json};

use crate::network::{NetworkRow, Networks};

const LEVEL: i32 = 9;

pub fn write(networks: &Networks, path: &str) -> io::Result<()> {
    let mut output = zstd::Encoder::new(File::create(path)?, LEVEL)?;
    for row in &networks.rows {
        let Some(asn) = row.asn else {
            continue;
        };
        let line = json!({
            "network": record(row),
            "company": networks.companies.get(&asn),
        });
        writeln!(output, "{line}")?;
    }
    output.finish()?;
    Ok(())
}

fn record(row: &NetworkRow) -> Value {
    let operator = &row.operator;
    json!({
        "asn": row.asn,
        "handle": row.handle,
        "users": row.users,
        "operator": {
            "company": operator.company,
            "category": operator.category,
            "website": operator.website,
            "address": operator.address,
            "country": operator.country,
            "abuse_email": operator.abuse_email,
            "since": operator.since,
            "tier": operator.tier,
            "cone": operator.cone,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::network::Operator;

    #[test]
    fn networks_without_addresses_keep_their_operator() {
        let operator = Operator { cone: Some(2675), ..Operator::default() };
        let row = NetworkRow { asn: Some(33891), operator, ..NetworkRow::default() };
        let record = record(&row);
        assert_eq!(
            (&record["asn"], &record["operator"]["cone"]),
            (&json!(33891), &json!(2675))
        );
    }
}
