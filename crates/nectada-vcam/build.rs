fn main() {
    #[cfg(target_os = "windows")]
    {
        let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
        let def_path = format!("{manifest_dir}/nectada_vcam.def");
        println!("cargo:rerun-if-changed={def_path}");
        println!("cargo:rustc-cdylib-link-arg=/DEF:{def_path}");
    }
}
