use std::fs;
use std::path::Path;

const HASHED_ASSETS: &[&str] = &[
    "static/style.css",
    "static/app.js",
    "static/theme-init.js",
    "static/icons.svg",
    "static/htmx.min.js",
];

fn fnv1a_update(mut hash: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01B3);
    }
    hash
}

fn main() {
    println!("cargo:rerun-if-changed=static");
    if !Path::new("static").exists() {
        println!("cargo:rustc-env=SAVEHUB_ASSET_HASH=dev");
        return;
    }

    let mut hash: u64 = 0xCBF2_9CE4_8422_2325;
    let mut found_any = false;
    for rel in HASHED_ASSETS {
        println!("cargo:rerun-if-changed={rel}");
        if let Ok(bytes) = fs::read(rel) {
            hash = fnv1a_update(hash, rel.as_bytes());
            hash = fnv1a_update(hash, &bytes);
            found_any = true;
        }
    }

    let tag = if found_any {
        format!("{hash:012x}").chars().take(10).collect()
    } else {
        "dev".to_string()
    };
    println!("cargo:rustc-env=SAVEHUB_ASSET_HASH={tag}");
}
