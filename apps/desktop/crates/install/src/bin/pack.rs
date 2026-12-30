//! For the packaging: `pack <setup stub> <stage folder> <version> <setup to write>`.

#[cfg(windows)]
fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [stub, stage, version, setup] = &args[..] else {
        eprintln!("pack <setup stub> <stage folder> <version> <setup to write>");
        std::process::exit(2);
    };
    let version = version.to_str().unwrap_or_default();
    let done = install::packed::pack(stub.as_ref(), stage.as_ref(), version, setup.as_ref());
    if let Err(error) = done {
        eprintln!("cannot pack the setup: {error}");
        std::process::exit(1);
    }
}

#[cfg(not(windows))]
fn main() {}
