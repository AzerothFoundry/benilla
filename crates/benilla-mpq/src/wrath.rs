//! Bounded imports from standard Wrath data archives. Keep the more permissive
//! single-unit layout out of the classic client's streaming reader.
use super::*;

impl Archive {
    /// Open a vanilla-layout V1/V2 archive for the Wrath importer. Custom archives
    /// with high offsets are not supported by the 32-bit block index.
    pub fn open_wrath(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let mut file = File::open(path)?;
        let len = file.metadata()?.len();
        let mut hdr = [0u8; 44];
        file.read_exact(&mut hdr)?;
        if !hdr.starts_with(b"MPQ\x1a") {
            return Err(Error::NotMpq);
        }
        let word = |i| u32::from_le_bytes(hdr[i..i + 4].try_into().unwrap());
        let ver = u16::from_le_bytes([hdr[12], hdr[13]]);
        if len > u32::MAX as u64 || ver > 1 || (ver == 1 && hdr[32..44] != [0; 12]) {
            return Err(Error::Unsupported(
                "Wrath import requires 32-bit MPQ offsets".into(),
            ));
        }
        if word(4) != if ver == 1 { 44 } else { 32 }
            || word(8) as u64 != len
            || u16::from_le_bytes([hdr[14], hdr[15]]) > 7
            || !word(24).is_power_of_two()
            || word(24) > 1 << 20
            || word(28) > 1 << 20
            || word(16) < word(4)
            || word(20) < word(4)
        {
            return Err(Error::Corrupt("invalid Wrath archive header".into()));
        }
        let archive = Self::open(path)?;
        let idx = &archive.index;
        for e in &idx.hash_table {
            if matches!(e.block_index, HASH_EMPTY | HASH_DELETED) {
                continue;
            }
            let Some(block) = idx.block_table.get(e.block_index as usize) else {
                return Err(Error::Corrupt("invalid Wrath block index".into()));
            };
            if block.flags & FLAG_EXISTS == 0
                || u64::from(block.file_pos) + u64::from(block.packed_size) > len
            {
                return Err(Error::Corrupt("invalid Wrath block bounds".into()));
            }
        }
        Ok(archive)
    }

    /// Read a complete visual asset. The cap applies to both stored and expanded
    /// data; a corrupt sector cannot move a read into the following file.
    pub fn read_wrath_file(&self, name: &str) -> Result<Vec<u8>> {
        const CAP: u32 = 96 * 1024 * 1024;
        let idx = &self.index;
        let block = idx.find(name).ok_or_else(|| Error::NotFound(name.into()))?;
        if block.flags & FLAG_EXISTS == 0 || block.flags & FLAG_DELETE_MARKER != 0 {
            return Err(Error::NotFound(name.into()));
        }
        if block.file_size > CAP
            || block.packed_size > CAP
            || block.flags & !(FLAG_EXISTS | FLAG_SINGLE_UNIT | FLAG_COMPRESS | 0x0400_0000) != 0
        {
            return Err(Error::Unsupported(format!(
                "unsupported Wrath block: {name}"
            )));
        }
        let expected = block.file_size as usize;
        let packed = block.packed_size as usize;
        if block.flags & FLAG_SINGLE_UNIT != 0 {
            if packed > expected || packed == 0 && expected != 0 {
                return Err(Error::Corrupt(format!("invalid single-unit size: {name}")));
            }
            let mut file = File::open(&idx.path)?;
            file.seek(SeekFrom::Start(
                idx.archive_offset + u64::from(block.file_pos),
            ))?;
            let mut bytes = vec![0; packed];
            file.read_exact(&mut bytes)?;
            if packed == expected {
                return Ok(bytes);
            }
            if block.flags & FLAG_COMPRESS != 0 && bytes[0] == 2 {
                let mut out = vec![0; expected + 1];
                let mut decoder = flate2::Decompress::new(true);
                let status = decoder
                    .decompress(&bytes[1..], &mut out, flate2::FlushDecompress::Finish)
                    .map_err(|e| Error::Decompress(format!("{name}: {e}")))?;
                if status == flate2::Status::StreamEnd && decoder.total_out() == expected as u64 {
                    out.truncate(expected);
                    return Ok(out);
                }
                return Err(Error::Corrupt(format!("single-unit size mismatch: {name}")));
            }
            return Err(Error::Unsupported(format!(
                "single-unit codec {}: {name}",
                bytes[0]
            )));
        }
        let file = self.open_file(name)?;
        if let Some(offsets) = &file.offsets {
            if (offsets[0] as usize) < offsets.len() * 4
                || offsets.last().copied().unwrap_or_default() as usize > packed
                || offsets.windows(2).any(|pair| {
                    pair[1] <= pair[0] || (pair[1] - pair[0]) as usize > idx.sector_size
                })
            {
                return Err(Error::Corrupt(format!("invalid sector bounds: {name}")));
            }
        } else if packed != expected {
            return Err(Error::Corrupt(format!("stored size mismatch: {name}")));
        }
        file.read_all()
    }
}
