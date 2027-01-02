//! MPQ v1 writer for a single local cache shard.
use anyhow::{ensure, Result};
use benilla_mpq::{encrypt_block, hash_string, hash_type};
use flate2::{write::ZlibEncoder, Compression};
use std::{
    fs::File,
    io::{BufWriter, Seek, Write},
    path::Path,
};

const SECTOR: usize = 4096;
const EXISTS: u32 = 0x8000_0000;
const COMPRESSED: u32 = 0x200;

fn words(out: &mut impl Write, data: &[u32]) -> Result<()> {
    for word in data {
        out.write_all(&word.to_le_bytes())?;
    }
    Ok(())
}

pub fn write(
    path: &Path,
    names: &[String],
    mut read: impl FnMut(&str) -> Result<Option<Vec<u8>>>,
) -> Result<()> {
    ensure!(names.len() < 1 << 20, "too many cache entries");
    let count = names.len() + 1;
    let slots = (count * 2).next_power_of_two();
    let mut hashes = vec![u32::MAX; slots * 4];
    let mut blocks = Vec::with_capacity(count * 4);
    let mut out = BufWriter::new(File::create_new(path)?);
    out.write_all(&[0; 32])?;
    let mut pos = 32u32;
    let mut packed = Vec::new();
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
    let mut list = String::new();
    for name in names.iter().map(String::as_str).chain(["(listfile)"]) {
        ensure!(
            name.is_ascii() && !name.contains(['\r', '\n', '\0']),
            "invalid cache path"
        );
        let index = blocks.len() / 4;
        let raw = if name == "(listfile)" {
            std::mem::take(&mut list).into_bytes()
        } else {
            let Some(bytes) = read(name)? else { continue };
            list.push_str(name);
            list.push_str("\r\n");
            bytes
        };
        let key = [
            hash_string(name, hash_type::NAME_A),
            hash_string(name, hash_type::NAME_B),
        ];
        let mut slot = hash_string(name, hash_type::TABLE_OFFSET) as usize & (slots - 1);
        loop {
            let row = &mut hashes[slot * 4..slot * 4 + 4];
            if row[3] == u32::MAX {
                row.copy_from_slice(&[key[0], key[1], 0, index as u32]);
                break;
            }
            ensure!(row[..2] != key, "duplicate MPQ key for {name}");
            slot = (slot + 1) & (slots - 1);
        }
        let size = u32::try_from(raw.len())?;
        packed.clear();
        packed.resize((raw.len().div_ceil(SECTOR) + 1) * 4, 0);
        // Compressed blocks start with sector offsets, including an end sentinel.
        for (i, chunk) in raw.chunks(SECTOR).enumerate() {
            let start = u32::try_from(packed.len())?;
            packed[i * 4..i * 4 + 4].copy_from_slice(&start.to_le_bytes());
            encoder.write_all(chunk)?;
            let data = encoder.reset(Vec::new())?;
            if data.len() + 1 < chunk.len() {
                packed.push(2);
                packed.extend_from_slice(&data);
            } else {
                packed.extend_from_slice(chunk);
            }
        }
        let (bytes, flags) = if packed.len() < raw.len() {
            let end = packed.len() as u32;
            let offset = raw.len().div_ceil(SECTOR) * 4;
            packed[offset..offset + 4].copy_from_slice(&end.to_le_bytes());
            (&packed, EXISTS | COMPRESSED)
        } else {
            (&raw, EXISTS)
        };
        blocks.extend_from_slice(&[pos, bytes.len() as u32, size, flags]);
        pos = u32::try_from(u64::from(pos) + bytes.len() as u64)?;
        out.write_all(bytes)?;
    }
    let count = blocks.len() / 4;
    let block_pos = u32::try_from(u64::from(pos) + hashes.len() as u64 * 4)?;
    let total = u32::try_from(u64::from(block_pos) + blocks.len() as u64 * 4)?;
    encrypt_block(
        &mut hashes,
        hash_string("(hash table)", hash_type::FILE_KEY),
    );
    encrypt_block(
        &mut blocks,
        hash_string("(block table)", hash_type::FILE_KEY),
    );
    words(&mut out, &hashes)?;
    words(&mut out, &blocks)?;
    out.rewind()?;
    words(
        &mut out,
        &[
            0x1a51504d,
            32,
            total,
            3 << 16,
            pos,
            block_pos,
            slots as u32,
            count as u32,
        ],
    )?;
    out.flush()?;
    out.get_ref().sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_cache_shard() -> Result<()> {
        let path = std::env::temp_dir().join(format!(
            "cache-shard-{}-{}.mpq",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        let names = vec![
            r"creature\horse.m2".to_owned(),
            "tiny.blp".to_owned(),
            "unsupported.m2".to_owned(),
        ];
        let mut model = vec![42; 2 * SECTOR];
        model.extend_from_slice(b"tail");
        write(&path, &names, |name| {
            if name == "unsupported.m2" {
                return Ok(None);
            }
            Ok(Some(if name == names[0] {
                model.clone()
            } else {
                b"tiny".to_vec()
            }))
        })?;
        assert!(write(&path, &[], |_| unreachable!()).is_err());
        assert!(path.metadata()?.len() < model.len() as u64);
        let archive = benilla_mpq::Archive::open(&path)?;
        assert_eq!(archive.read_file(r"Creature\Horse.M2")?, model);
        assert_eq!(archive.read_file("tiny.blp")?, b"tiny");
        assert!(!archive.contains("unsupported.m2"));
        assert_eq!(
            archive.read_file("(listfile)")?,
            b"creature\\horse.m2\r\ntiny.blp\r\n"
        );
        drop(archive);
        std::fs::remove_file(path)?;
        Ok(())
    }
}
