//! Puts the Nexis icon into the Windows program file.

fn main() {
    println!("cargo:rerun-if-changed=nexis.rc");
    println!("cargo:rerun-if-changed=../../assets/brand/nexis.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("nexis.rc", embed_resource::NONE)
            .manifest_optional()
            .expect("embed the icon");
    }
}
