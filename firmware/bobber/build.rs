use std::{env, fs, path::PathBuf};

fn catalog_value(text: &str, section: &str, key: &str) -> String {
    let mut current = "";
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if let Some(header) = line
            .strip_prefix('[')
            .and_then(|line| line.strip_suffix(']'))
        {
            current = header;
        } else if current == section {
            if let Some((name, value)) = line.split_once('=') {
                if name.trim() == key {
                    return value.trim().trim_matches('"').into();
                }
            }
        }
    }
    panic!("missing catalog value {section}.{key}");
}

fn main() {
    let registry = "../../products/registry.toml";
    let catalog = "../../products/bobber/product.toml";
    let registry_text = fs::read_to_string(registry).expect("read product registry");
    let catalog_text = fs::read_to_string(catalog).expect("read Bobber product catalog");
    let product: u16 = catalog_value(&registry_text, "products", "bobber")
        .parse()
        .expect("product number");
    let board: u16 = catalog_value(&registry_text, "boards", "rp2040-zero")
        .parse()
        .expect("board number");
    let min = catalog_value(&catalog_text, "boards.rp2040-zero.firmware", "min_protocol");
    let major = env!("CARGO_PKG_VERSION_MAJOR");
    let minor = env!("CARGO_PKG_VERSION_MINOR");
    let patch = env!("CARGO_PKG_VERSION_PATCH");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory"));
    fs::write(out.join("identity.rs"), format!(
        "const PRODUCT: u16 = {product};\nconst BOARD: u16 = {board};\n\
         const FIRMWARE_VERSION: FirmwareVersion = FirmwareVersion {{ major: {major}, minor: {minor}, patch: {patch} }};\n"
    )).expect("write firmware identity");
    println!("cargo:rerun-if-changed={registry}");
    println!("cargo:rerun-if-changed={catalog}");
    println!("cargo:rustc-env=SOLMARIN_PRODUCT_NUM={product}");
    println!("cargo:rustc-env=SOLMARIN_BOARD_NUM={board}");
    println!("cargo:rustc-env=SOLMARIN_MIN_PROTOCOL={min}");
    println!("cargo:rerun-if-changed=memory.x");
    if env::var_os("CARGO_FEATURE_EMBEDDED").is_some() {
        fs::copy("memory.x", out.join("memory.x")).expect("copy board memory map");
        println!("cargo:rustc-link-search={}", out.display());
    }
}
