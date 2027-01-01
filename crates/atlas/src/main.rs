// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

mod build;
mod bulk;
mod categories;
mod domains;
mod emails;
mod names;
mod output;
mod resolve;
mod routing;
mod search;
mod sources;
mod space;
mod world;

const USAGE: &str = "usage:
  atlas domains <directory of sources> <output>
  atlas resolve <mode> <resolvers> <domains> <output>
    modes: websites, regions, policies, servers, mail
  atlas build <directory of sources> <output>
  atlas emails list <directory of sources> <output>
  atlas emails build <directory of sources> <output directory>";

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let result = match arguments.as_slice() {
        ["resolve", mode, resolvers, domains, output] => {
            resolve::run(mode, resolvers, domains, output)
        }
        ["domains", sources, output] => domains::run(sources, output),
        ["emails", "list", sources, output] => emails::list(sources, output),
        ["emails", "build", sources, output] => emails::build(sources, output),
        ["build", sources, output] => build::run(sources, output),
        _ => Err(std::io::Error::other(USAGE)),
    };
    if let Err(error) = result {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
}
