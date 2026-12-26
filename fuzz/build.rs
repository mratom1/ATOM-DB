fn main() {
    println!("cargo:rerun-if-env-changed=ATOMDB_GUARDS_OBJECT");
    let path = std::env::var("ATOMDB_GUARDS_OBJECT").expect("run fuzz/run.sh");
    println!("cargo:rustc-link-arg={path}");
}
