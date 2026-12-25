//! Sets a condition. Reports leave build scripts out.

fn main() {
    println!("cargo::rustc-check-cfg=cfg(special)");
    println!("cargo::rustc-cfg=special");
}
