mod build;
mod bulk;
mod categories;
mod domains;
mod encyclopedia;
mod holders;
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
  atlas resolve <websites | policies | servers> <resolvers> <domains> <output>
  atlas build <directory of sources> <output>";

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let result = match arguments.as_slice() {
        ["resolve", mode, resolvers, domains, output] => {
            resolve::run(mode, resolvers, domains, output)
        }
        ["domains", sources, output] => domains::run(sources, output),
        ["build", sources, output] => build::run(sources, output),
        _ => Err(std::io::Error::other(USAGE)),
    };
    if let Err(error) = result {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
}
