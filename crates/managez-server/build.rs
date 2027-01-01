use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

include!("../../scripts/build_version.rs");

const CRC_TABLE: [u32; 256] = make_crc_table();

const fn make_crc_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut crc = i as u32;
        let mut j = 0;
        while j < 8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
            j += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &byte in data {
        crc = CRC_TABLE[((crc ^ byte as u32) & 0xff) as usize] ^ (crc >> 8);
    }
    !crc
}

fn collect_files(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(read_dir) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = read_dir
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .collect();
    paths.sort();
    for path in paths {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name == "target" || name == ".git" {
            continue;
        }
        if path.is_dir() {
            collect_files(root, &path, out);
        } else if path.is_file() {
            out.push(path);
        }
    }
}

fn write_zip(
    root: &Path,
    files: &[PathBuf],
    extra_files: &[(&str, &[u8])],
    destination: &Path,
) -> std::io::Result<()> {
    struct CentralEntry {
        name: String,
        crc: u32,
        size: u32,
        offset: u32,
    }

    let mut entries: Vec<(String, Vec<u8>)> = Vec::with_capacity(files.len() + extra_files.len());
    for path in files {
        let relative = path
            .strip_prefix(root)
            .map_err(|err| std::io::Error::new(std::io::ErrorKind::Other, err))?;
        let name = relative
            .components()
            .map(|part| part.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        entries.push((name, fs::read(path)?));
    }
    for (name, contents) in extra_files {
        entries.push(((*name).to_owned(), contents.to_vec()));
    }

    let mut data = Vec::new();
    let mut central = Vec::new();
    for (name, contents) in &entries {
        let size = u32::try_from(contents.len()).map_err(|_| {
            std::io::Error::new(std::io::ErrorKind::Other, "file too large for zip")
        })?;
        let crc = crc32(contents);
        let offset = u32::try_from(data.len())
            .map_err(|_| std::io::Error::new(std::io::ErrorKind::Other, "archive too large"))?;
        let name_bytes = name.as_bytes();
        let name_len = u16::try_from(name_bytes.len())
            .map_err(|_| std::io::Error::new(std::io::ErrorKind::Other, "path too long for zip"))?;

        // Local file header, stored (no compression) for a dependency-free writer.
        data.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        data.extend_from_slice(&20u16.to_le_bytes());
        data.extend_from_slice(&0u16.to_le_bytes());
        data.extend_from_slice(&0u16.to_le_bytes());
        data.extend_from_slice(&0u16.to_le_bytes());
        data.extend_from_slice(&0u16.to_le_bytes());
        data.extend_from_slice(&crc.to_le_bytes());
        data.extend_from_slice(&size.to_le_bytes());
        data.extend_from_slice(&size.to_le_bytes());
        data.extend_from_slice(&name_len.to_le_bytes());
        data.extend_from_slice(&0u16.to_le_bytes());
        data.extend_from_slice(name_bytes);
        data.extend_from_slice(contents);

        central.push(CentralEntry {
            name: name.clone(),
            crc,
            size,
            offset,
        });
    }

    let central_offset = u32::try_from(data.len())
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::Other, "archive too large"))?;
    for entry in &central {
        let name_bytes = entry.name.as_bytes();
        let name_len = u16::try_from(name_bytes.len())
            .map_err(|_| std::io::Error::new(std::io::ErrorKind::Other, "path too long for zip"))?;
        data.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        data.extend_from_slice(&20u16.to_le_bytes());
        data.extend_from_slice(&20u16.to_le_bytes());
        data.extend_from_slice(&0u16.to_le_bytes());
        data.extend_from_slice(&0u16.to_le_bytes());
        data.extend_from_slice(&0u16.to_le_bytes());
        data.extend_from_slice(&0u16.to_le_bytes());
        data.extend_from_slice(&entry.crc.to_le_bytes());
        data.extend_from_slice(&entry.size.to_le_bytes());
        data.extend_from_slice(&entry.size.to_le_bytes());
        data.extend_from_slice(&name_len.to_le_bytes());
        data.extend_from_slice(&0u16.to_le_bytes());
        data.extend_from_slice(&0u16.to_le_bytes());
        data.extend_from_slice(&0u16.to_le_bytes());
        data.extend_from_slice(&0u16.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());
        data.extend_from_slice(&entry.offset.to_le_bytes());
        data.extend_from_slice(name_bytes);
    }
    let central_size = u32::try_from(data.len())
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::Other, "archive too large"))?
        - central_offset;
    let count = u16::try_from(central.len())
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::Other, "too many files for zip"))?;

    data.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    data.extend_from_slice(&0u16.to_le_bytes());
    data.extend_from_slice(&0u16.to_le_bytes());
    data.extend_from_slice(&count.to_le_bytes());
    data.extend_from_slice(&count.to_le_bytes());
    data.extend_from_slice(&central_size.to_le_bytes());
    data.extend_from_slice(&central_offset.to_le_bytes());
    data.extend_from_slice(&0u16.to_le_bytes());

    let mut file = fs::File::create(destination)?;
    file.write_all(&data)?;
    Ok(())
}

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let root = manifest_dir
        .parent()
        .and_then(Path::parent)
        .expect("server crate lives in crates/managez-server")
        .to_path_buf();
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));

    emit_build_version_rerun(&root);
    println!(
        "cargo:rerun-if-changed={}",
        root.join("Cargo.toml").display()
    );
    println!("cargo:rerun-if-changed={}", root.join("crates").display());
    println!(
        "cargo:rerun-if-changed={}",
        root.join("scripts/build_version.rs").display()
    );

    let mut files = Vec::new();
    for name in ["Cargo.toml", "Cargo.lock", "scripts/build_version.rs"] {
        let path = root.join(name);
        if path.is_file() {
            files.push(path);
        }
    }
    collect_files(&root, &root.join("crates"), &mut files);
    for file in &files {
        println!("cargo:rerun-if-changed={}", file.display());
    }

    let build_version = compute_build_version(&root);
    let extra = [(".managez-build-version", build_version.as_bytes())];
    let destination = out_dir.join("agent-source.zip");
    write_zip(&root, &files, &extra, &destination).expect("write agent source zip");
}
