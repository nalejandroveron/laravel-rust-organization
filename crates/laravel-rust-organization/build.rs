//! Build script for `laravel-rust-organization`.

fn main() {
    println!("cargo::rerun-if-changed=database/migrations");
    println!("cargo::rerun-if-changed=lang");
    println!("cargo::rerun-if-changed=resources/views");
}
