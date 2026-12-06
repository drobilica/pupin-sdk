#[cfg(target_os = "linux")]
mod device;
#[cfg(target_os = "linux")]
mod fixtures;

#[cfg(target_os = "linux")]
fn main() {
    if let Err(error) = device::run() {
        eprintln!("megalink-sim: {error}");
        std::process::exit(1);
    }
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("megalink-sim requires Linux");
    std::process::exit(1);
}
