#[cfg(target_os = "linux")]
mod http;
#[cfg(target_os = "linux")]
mod view;

#[cfg(target_os = "linux")]
fn run() -> Result<(), String> {
    use megalink_client::pair_wifi_in;
    use megalink_secure::store::Store;

    let args: Vec<_> = std::env::args().skip(1).collect();
    let usage = "usage: megalink-web [--pair] HOST:PORT";
    match args.as_slice() {
        [flag] if flag == "--help" || flag == "-h" => println!("{usage}"),
        [flag, address] if flag == "--pair" => {
            let store = Store::browser().map_err(|e| e.to_string())?;
            eprintln!("Select Pair for viewing on the device, then enter its eight-digit code.");
            let mut code = zeroize::Zeroizing::new(String::new());
            std::io::stdin()
                .read_line(&mut code)
                .map_err(|e| e.to_string())?;
            pair_wifi_in(&store, address, code.trim(), "Browser viewer")?;
            view::View::open(&store, address)?;
            println!("Browser viewer paired for viewing.");
        }
        [address] if !address.starts_with('-') => {
            let store = Store::browser().map_err(|e| e.to_string())?;
            http::serve(view::View::open(&store, address)?).map_err(|e| e.to_string())?;
        }
        _ => return Err(usage.into()),
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn main() {
    if let Err(error) = run() {
        eprintln!("megalink-web: {error}");
        std::process::exit(1);
    }
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("megalink-web requires Linux");
    std::process::exit(1);
}
