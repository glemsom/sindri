use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=src/bash/driver.c");
    println!("cargo:rerun-if-env-changed=BASH_INCLUDE_DIR");
    println!("cargo:rerun-if-env-changed=CC");
    let headers = env::var("BASH_INCLUDE_DIR").unwrap_or_else(|_| "/usr/include/bash".into());
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("sindri-bash.so");
    let status = Command::new(env::var("CC").unwrap_or_else(|_| "cc".into()))
        .args(["-shared", "-fPIC", "-Wall", "-Wextra", "-Werror"])
        .arg(format!("-I{headers}"))
        .arg(format!("-I{headers}/include"))
        .arg(format!("-I{headers}/builtins"))
        .args(["src/bash/driver.c", "-o"])
        .arg(output)
        .status()
        .expect("a C compiler is required for the persistent Bash driver");
    assert!(
        status.success(),
        "cannot build Bash driver; install Bash development headers or set BASH_INCLUDE_DIR"
    );
}
