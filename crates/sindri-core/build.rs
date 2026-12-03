use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=src/bash/driver.c");
    println!("cargo:rerun-if-env-changed=BASH_INCLUDE_DIR");
    println!("cargo:rerun-if-env-changed=CC");
    println!("cargo:rerun-if-env-changed=BASH_DRIVER_BASH");
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("sindri-bash.so");
    if env::var_os("CARGO_FEATURE_EXPERIMENTAL_NATIVE_BASH").is_none() {
        std::fs::write(output, []).unwrap();
        println!("cargo:rustc-env=SINDRI_BASH_VERSION=disabled");
        return;
    }
    let host = env::var("HOST").unwrap();
    let target = env::var("TARGET").unwrap();
    assert!(
        host == target && target.ends_with("-linux-gnu"),
        "experimental-native-bash requires a native Linux GNU build; cross/musl driver builds are unsupported"
    );
    let bash = env::var("BASH_DRIVER_BASH").unwrap_or_else(|_| "/bin/bash".into());
    let version = Command::new(&bash)
        .args(["--noprofile", "--norc", "-c", "printf %s \"$BASH_VERSION\""])
        .output()
        .expect("cannot inspect build Bash");
    assert!(
        version.status.success(),
        "cannot inspect build Bash version"
    );
    let version = String::from_utf8(version.stdout).unwrap();
    assert!(
        !version.is_empty()
            && version
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".()-".contains(&b)),
        "invalid build Bash version"
    );
    println!("cargo:rustc-env=SINDRI_BASH_VERSION={version}");
    let headers = env::var("BASH_INCLUDE_DIR").unwrap_or_else(|_| "/usr/include/bash".into());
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
