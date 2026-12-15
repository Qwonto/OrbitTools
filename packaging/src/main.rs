#![cfg_attr(windows, windows_subsystem = "windows")]
#![cfg_attr(not(windows), allow(dead_code))]
mod core;
#[cfg(windows)]
mod native;
mod products;

#[cfg(windows)]
fn main() {
    native::run();
}

#[cfg(not(windows))]
fn main() {
    println!("This is the Windows x64 setup project. Use cargo test for host-side checks.");
}

#[cfg(test)]
mod tests;
