//! Generates the `abeds.v1` gRPC code from the `.proto` files, on every change to them.
//!
//! The compiler is `protox`, a crate, so a build needs no installed `protoc`. The descriptor set is
//! written next to the code; the crate exposes it as `pb::DESCRIPTOR`.

use std::path::PathBuf;

use prost::Message as _;

const PROTO_ROOT: &str = "../../proto";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(format!("{PROTO_ROOT}/abeds/v1"))?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<_, _>>()?;
    // Sorted, because `read_dir` has no fixed order.
    files.sort();

    let out = PathBuf::from(std::env::var("OUT_DIR")?);
    let descriptors = protox::compile(&files, [PROTO_ROOT])?;

    std::fs::write(out.join("abeds_v1.bin"), descriptors.encode_to_vec())?;
    tonic_prost_build::configure()
        // Ordered maps keep the bytes repeatable, so the recorded answers can be compared as bytes.
        .btree_map(".")
        // The session log keeps messages as JSON.
        .message_attribute(".abeds.v1", "#[derive(serde::Serialize)]")
        .compile_fds(descriptors)?;

    println!("cargo::rerun-if-changed={PROTO_ROOT}");
    Ok(())
}
