use std::{
    fs::File,
    io,
    net::{IpAddr, Ipv4Addr},
    path::Path,
};

pub fn names(directory: &Path, address: IpAddr) -> Vec<String> {
    match address {
        IpAddr::V4(address) => read(directory, address).unwrap_or_default(),
        IpAddr::V6(_) => Vec::new(),
    }
}

fn read(directory: &Path, address: Ipv4Addr) -> io::Result<Vec<String>> {
    let [first, second, ..] = address.octets();
    let network = directory.join(format!("v4/{first}/{second}.tsv.zst"));
    let records = zstd::decode_all(File::open(network)?)?;
    let records = String::from_utf8_lossy(&records);

    let own = format!("{address}\t");
    let names = records
        .lines()
        .skip_while(|record| !record.starts_with(&own))
        .map_while(|record| record.strip_prefix(&own));
    Ok(names.map(String::from).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn every_name_of_exactly_this_address_is_found() {
        let directory = std::env::temp_dir().join("iplore-site-names");
        fs::create_dir_all(directory.join("v4/8")).unwrap();
        let records = "8.8.8.8\tdns.google\n8.8.8.8\tsecond\n8.8.8.80\tother\n";
        let records = zstd::encode_all(records.as_bytes(), 3).unwrap();
        fs::write(directory.join("v4/8/8.tsv.zst"), records).unwrap();

        let names = |address: &str| names(&directory, address.parse().unwrap());
        assert_eq!(names("8.8.8.8"), ["dns.google", "second"]);
        assert_eq!(names("8.8.8.80"), ["other"]);
        for unnamed in ["8.8.8.0", "8.8.8.9", "9.9.9.9", "2001:db8::1"] {
            assert!(names(unnamed).is_empty(), "{unnamed}");
        }
        fs::remove_dir_all(directory).unwrap();
    }
}
