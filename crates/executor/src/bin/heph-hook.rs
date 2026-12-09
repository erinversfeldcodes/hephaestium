//! The command check on its own, for a worker image: the same `hook` the executor runs, in a
//! binary that holds nothing else of it to start. A run in a container calls it by a path in the
//! image.

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    executor::hook::run(&args)
}
