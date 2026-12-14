//! The load helper on its own, for a worker image: the same `load` the `heph` command has, in a
//! binary that holds nothing else of it to start. A run in a container calls it as `heph`.

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    heph::load::front(&args)
}
