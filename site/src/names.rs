use std::{
    fs,
    io::{self, ErrorKind},
    net::{IpAddr, Ipv4Addr},
    path::Path,
};
use zstd::zstd_safe::find_frame_compressed_size;

const NETWORKS_PER_PART: u8 = 8;

pub fn names(directory: &Path, address: IpAddr) -> Vec<String> {
    match address {
        IpAddr::V4(address) => read(directory, address).unwrap_or_default(),
        IpAddr::V6(_) => Vec::new(),
    }
}

fn read(directory: &Path, address: Ipv4Addr) -> io::Result<Vec<String>> {
    let [first, second, third, _] = address.octets();
    let network = directory.join(format!("v4/{first}/{second}.tsv.zst"));
    let records = zstd::decode_all(part_with(&fs::read(network)?, third)?)?;
    let records = String::from_utf8_lossy(&records);

    let own = format!("{address}\t");
    let names = records
        .lines()
        .skip_while(|record| !record.starts_with(&own))
        .map_while(|record| record.strip_prefix(&own));
    Ok(names.map(String::from).collect())
}

fn part_with(mut file: &[u8], third: u8) -> io::Result<&[u8]> {
    for _ in 0..third / NETWORKS_PER_PART {
        file = &file[first_part_size(file)?..];
    }
    Ok(&file[..first_part_size(file)?])
}

fn first_part_size(file: &[u8]) -> io::Result<usize> {
    find_frame_compressed_size(file).map_err(|_| ErrorKind::InvalidData.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn file_of_parts(text: impl Fn(u8) -> String) -> Vec<u8> {
        let parts = (0..32).map(|part| zstd::encode_all(text(part).as_bytes(), 3));
        parts.map(Result::unwrap).collect::<Vec<_>>().concat()
    }

    #[test]
    fn only_the_part_with_the_address_is_read() {
        let file = file_of_parts(|part| part.to_string());
        for (third, part) in [(0, "0"), (7, "0"), (8, "1"), (255, "31")] {
            let content = zstd::decode_all(part_with(&file, third).unwrap()).unwrap();
            assert_eq!(content, part.as_bytes());
        }
        assert!(part_with(&[], 0).is_err());
        assert!(part_with(&file[..file.len() - 1], 255).is_err());
    }

    #[test]
    fn every_name_of_exactly_this_address_is_found() {
        let directory = std::env::temp_dir().join("iplore-site-names");
        fs::create_dir_all(directory.join("v4/8")).unwrap();
        let records = "8.8.8.8\tdns.google\n8.8.8.8\tsecond\n8.8.8.80\tother\n";
        let file = file_of_parts(|part| match part {
            1 => records.into(),
            _ => String::new(),
        });
        fs::write(directory.join("v4/8/8.tsv.zst"), file).unwrap();

        let names = |address: &str| names(&directory, address.parse().unwrap());
        assert_eq!(names("8.8.8.8"), ["dns.google", "second"]);
        assert_eq!(names("8.8.8.80"), ["other"]);
        for unnamed in ["8.8.8.0", "8.8.8.9", "9.9.9.9", "2001:db8::1"] {
            assert!(names(unnamed).is_empty(), "{unnamed}");
        }
        fs::remove_dir_all(directory).unwrap();
    }
}
