#[cfg(target_os = "linux")]
fn main() {
    if let Err(error) = megalink_sim::run(std::env::args_os().skip(1)) {
        eprintln!("megalink-sim: {error}");
        std::process::exit(1);
    }
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("megalink-sim requires Linux");
    std::process::exit(1);
}
