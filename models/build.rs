extern crate tonic_prost_build;

// https://docs.rs/prost-build/latest/prost_build/struct.Config.html
// https://docs.rs/tonic-build/latest/tonic_build/struct.Builder.html#

use std::path::Path;
use std::{env, fs};

fn main() {
    let manifest_dir = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).to_path_buf();
    let proto_src_dir = manifest_dir.join("src/main/protobuf");
    let scala_proto_base_dir = manifest_dir.join("src");

    let proto_files = [
        "CasperMessage.proto",
        "DeployServiceCommon.proto",
        "DeployServiceV1.proto",
        "DeployQueueV1.proto",
        "ProposeServiceCommon.proto",
        "ProposeServiceV1.proto",
        "RhoTypes.proto",
        "ServiceError.proto",
        "routing.proto",
    ];

    let absolute_proto_files: Vec<_> = proto_files.iter().map(|f| proto_src_dir.join(f)).collect();

    // Tell Cargo to only rerun this build script if proto files change
    for proto_file in &absolute_proto_files {
        println!("cargo:rerun-if-changed={}", proto_file.display());
    }
    // Also watch the scalapb proto used for imports
    println!(
        "cargo:rerun-if-changed={}",
        scala_proto_base_dir.join("scalapb/scalapb.proto").display()
    );

    let out_dir = std::path::PathBuf::from(env::var("OUT_DIR").unwrap());

    tonic_prost_build::configure()
        .file_descriptor_set_path(out_dir.join("models_descriptor.bin"))
        .build_client(true)
        .build_server(true)
        .btree_map(".")
        .message_attribute(
            ".rhoapi",
            "#[derive(serde::Serialize, serde::Deserialize, utoipa::ToSchema)]",
        )
        .message_attribute(".rhoapi", "#[derive(Eq, Ord, PartialOrd)]")
        .message_attribute(".rhoapi", "#[repr(C)]")
        .enum_attribute(
            ".rhoapi",
            "#[derive(serde::Serialize, serde::Deserialize, utoipa::ToSchema)]",
        )
        .enum_attribute(".rhoapi", "#[derive(Eq, Ord, PartialOrd)]")
        .enum_attribute(".rhoapi", "#[repr(C)]")
        .bytes(".casper")
        .bytes(".routing")
        // needed for grpc services from deploy_grpc_service_v1.rs to avoid upper camel case warnings
        .server_mod_attribute(".", "#[allow(non_camel_case_types)]")
        .client_mod_attribute(".", "#[allow(non_camel_case_types)]")
        .compile_protos(
            &absolute_proto_files,
            &[proto_src_dir, manifest_dir, scala_proto_base_dir],
        )
        .expect("Failed to compile proto files");

    // Remove PartialEq from specific generated structs from rhoapi.rs
    let out_dir = std::env::var("OUT_DIR").unwrap();
    let file_path = format!("{}/rhoapi.rs", out_dir);
    let content = fs::read_to_string(&file_path).expect("Unable to read file");

    let modified_content = content
        .lines()
        .map(|line| {
            if line.contains("#[derive(Clone, PartialEq, ::prost::Message)]")
                || line.contains("#[derive(Clone, PartialEq, ::prost::Oneof)]")
                || line.contains("#[derive(Clone, Copy, PartialEq, ::prost::Message)]")
                || line.contains("#[derive(Clone, Copy, PartialEq, ::prost::Oneof)]")
            {
                line.replace("PartialEq,", "")
            } else if line.contains("#[derive(Clone, Copy, PartialEq, Eq, Hash, ::prost::Message)]")
                || line.contains("#[derive(Clone, Copy, PartialEq, Eq, Hash, ::prost::Oneof)]")
                || line.contains("#[derive(Clone, PartialEq, Eq, Hash, ::prost::Message)]")
                || line.contains("#[derive(Clone, PartialEq, Eq, Hash, ::prost::Oneof)]")
            {
                line.replace("PartialEq, Eq, Hash,", "")
            } else {
                line.to_string()
            }
        })
        .collect::<Vec<String>>()
        .join("\n");

    // Normalize locally_free in serde serialization — always serialize as empty vec.
    // This matches Scala's AlwaysEqual semantics where locally_free is a transient
    // analysis field that must not affect Blake2b256 channel hashes in RSpace.
    let modified_content = modified_content.replace(
        "pub locally_free: ::prost::alloc::vec::Vec<u8>,",
        "#[serde(serialize_with = \"crate::rust::serde_helpers::serialize_as_empty_bytes\")]\n    pub locally_free: ::prost::alloc::vec::Vec<u8>,",
    );

    let modified_content = without_derived_serde(&modified_content, "Par");
    let modified_content = without_derived_serde(&modified_content, "ReceiveBind");
    let modified_content = without_derived_serde(&modified_content, "TaggedContinuation");
    let modified_content = without_derived_serde(&modified_content, "ListParWithRandom");
    let modified_content = without_derived_serde(&modified_content, "Send");
    let modified_content = without_derived_serde(&modified_content, "New");

    fs::write(file_path, modified_content).expect("Unable to write file");
}

fn without_derived_serde(content: &str, name: &str) -> String {
    let derives = "#[derive(serde::Serialize, serde::Deserialize, utoipa::ToSchema)]\n#[derive(Eq, Ord, PartialOrd)]\n#[repr(C)]\n#[derive(Clone,  ::prost::Message)]\n";
    let head = format!("{derives}pub struct {name} {{\n");
    let start = content
        .find(&head)
        .unwrap_or_else(|| panic!("generated struct {name} not found"));
    let body_start = start + head.len();
    let body_end = body_start
        + content[body_start..]
            .find("\n}\n")
            .unwrap_or_else(|| panic!("end of generated struct {name} not found"));
    let body = content[body_start..body_end].replace(
        "#[serde(serialize_with = \"crate::rust::serde_helpers::serialize_as_empty_bytes\")]\n    ",
        "",
    );
    format!(
        "{}{}{}{}",
        &content[..start],
        head.replace(
            "#[derive(serde::Serialize, serde::Deserialize, utoipa::ToSchema)]",
            "#[derive(utoipa::ToSchema)]"
        ),
        body,
        &content[body_end..]
    )
}
