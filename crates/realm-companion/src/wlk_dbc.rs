//! Project the Wrath visual tables into the 5875 schemas used by benilla-formats.
//! An offline Companion overlay, never a replacement for the game's DBC reader.
//! Keep the classic starting outfits, class combinations and spell visuals untouched.

use anyhow::{ensure, Context, Result};
use std::collections::{BTreeMap, HashMap};

pub fn build(
    mut classic: impl FnMut(&str) -> Option<Vec<u8>>,
    mut wlk: impl FnMut(&str) -> Option<Vec<u8>>,
) -> Result<BTreeMap<String, Vec<u8>>> {
    use Layout::*;
    let mut out = BTreeMap::new();
    for (name, layout) in [
        ("ChrRaces", Races),
        ("CharSections", Sections),
        ("CharHairGeosets", Hair),
        ("CharacterFacialHairStyles", Facial),
        ("HelmetGeosetVisData", Helm),
        ("ItemDisplayInfo", Items),
        ("CreatureModelData", Models),
        ("CreatureDisplayInfo", Displays),
        ("CreatureDisplayInfoExtra", Extra),
    ] {
        let path = format!(r"DBFilesClient\{name}.dbc");
        let original = classic(&path).with_context(|| format!("missing Classic {path}"))?;
        let source = wlk(&path).with_context(|| format!("missing Wrath {path}"))?;
        let merged =
            merge(layout, &original, &source).with_context(|| format!("converting {path}"))?;
        out.insert(path, merged);
    }
    Ok(out)
}

#[derive(Clone, Copy, PartialEq)]
enum Layout {
    Races,
    Sections,
    Hair,
    Facial,
    Helm,
    Items,
    Models,
    Displays,
    Extra,
}

impl Layout {
    // Field counts and string columns of the *output* layout. ItemDisplayInfo
    // drops Wrath's second icon, and CreatureDisplayInfo drops its portrait.
    fn schema(self) -> (usize, usize, &'static [usize]) {
        match self {
            Self::Races => (29, 69, &[6, 15, 17, 18, 19, 20, 21, 22, 23, 24, 26, 27, 28]),
            Self::Sections => (10, 10, &[6, 7, 8]),
            Self::Hair => (6, 6, &[]),
            Self::Facial => (9, 8, &[]),
            Self::Helm => (6, 8, &[]),
            Self::Items => (23, 25, &[1, 2, 3, 4, 5, 14, 15, 16, 17, 18, 19, 20, 21]),
            Self::Models => (16, 28, &[2]),
            Self::Displays => (12, 16, &[6, 7, 8]),
            Self::Extra => (19, 21, &[18]),
        }
    }

    fn key(self, row: &[u32]) -> [u32; 3] {
        // FacialHair has no record ID: a race has separate rows per sex and style.
        if self == Self::Facial {
            [row[0], row[1], row[2]]
        } else {
            [row[0], 0, 0]
        }
    }

    fn include(self, row: &[u32], exists: bool) -> bool {
        let playable = |race| matches!(race, 1..=8 | 10 | 11);
        match self {
            Self::Races => matches!(row[0], 10 | 11),
            Self::Sections | Self::Hair => playable(row[1]),
            Self::Facial => playable(row[0]),
            // Helm masks include two additional race bits even on classic helmets.
            Self::Helm => true,
            // Keep the existing items, glows and creature references byte-for-byte.
            Self::Items | Self::Models | Self::Displays | Self::Extra => !exists,
        }
    }

    fn project(self, w: &[u32], dst: &mut [u32]) {
        match self {
            Self::Races => {
                dst[..7].copy_from_slice(&w[..7]);
                dst[7] = 1f32.to_bits();
                dst[8..10].copy_from_slice(&w[7..9]);
                // Legacy spell references are not imported from Wrath.
                dst[12..14].copy_from_slice(&w[9..11]);
                dst[15..17].copy_from_slice(&w[11..13]);
                // First eight locales, then their flags and the three dial tokens.
                dst[17..25].copy_from_slice(&w[14..22]);
                dst[25] = w[30];
                dst[26..29].copy_from_slice(&w[65..68]);
            }
            Self::Sections => {
                dst[..4].copy_from_slice(&w[..4]);
                dst[4..6].copy_from_slice(&w[8..10]);
                dst[6..9].copy_from_slice(&w[4..7]);
                // Classic bit 0 means unavailable. Wrath bit 0 means selectable;
                // leave DK-only and barber variations renderable but out of the
                // ordinary Classic create grid.
                dst[9] = u32::from(w[7] & 5 != 1);
            }
            Self::Facial => {
                dst[..3].copy_from_slice(&w[..3]);
                // 5875 +0x18/1c/20 select groups 100, 300 and 200 respectively.
                dst[6..9].copy_from_slice(&w[3..6]);
            }
            Self::Hair | Self::Helm | Self::Models => dst.copy_from_slice(&w[..dst.len()]),
            Self::Items => {
                dst[..6].copy_from_slice(&w[..6]);
                dst[6..22].copy_from_slice(&w[7..23]);
                // No Wrath spell effects in this importer. A Wrath visual ID
                // must not be resolved against an unrelated classic effect.
                dst[22] = 0;
            }
            Self::Displays => {
                dst[..9].copy_from_slice(&w[..9]);
                dst[9..12].copy_from_slice(&w[10..13]);
            }
            Self::Extra => {
                dst[..18].copy_from_slice(&w[..18]);
                dst[18] = w[20]; // bake texture follows the extra slot and flags
            }
        }
    }
}

fn word(bytes: &[u8]) -> u32 {
    u32::from_le_bytes(bytes[..4].try_into().unwrap())
}

struct Table<'a> {
    records: &'a [u8],
    strings: &'a [u8],
    stride: usize,
}

impl<'a> Table<'a> {
    fn parse(bytes: &'a [u8], fields: usize) -> Result<Self> {
        ensure!(
            bytes.len() >= 20 && &bytes[..4] == b"WDBC",
            "invalid WDBC header"
        );
        let count = word(&bytes[4..]) as usize;
        let stride = fields * 4;
        let strings = word(&bytes[16..]) as usize;
        ensure!(
            word(&bytes[8..]) as usize == fields && word(&bytes[12..]) as usize == stride,
            "expected a {fields}-column visual table"
        );
        // These nine tables are all dwords. Never infer the stride from an
        // input file or allocate from an unchecked row count.
        ensure!(
            count > 0 && count <= 250_000 && strings <= 32 << 20,
            "invalid table size"
        );
        let end = 20 + count * stride;
        ensure!(
            bytes.len() == end + strings,
            "invalid record or string block length"
        );
        let strings = &bytes[end..];
        ensure!(
            strings.first() == Some(&0) && strings.last() == Some(&0),
            "invalid string block"
        );
        Ok(Self {
            records: &bytes[20..end],
            strings,
            stride,
        })
    }

    fn rows(&self) -> impl Iterator<Item = &[u8]> {
        self.records.chunks_exact(self.stride)
    }
}

fn merge(layout: Layout, classic: &[u8], wrath: &[u8]) -> Result<Vec<u8>> {
    let (columns, width, refs) = layout.schema();
    let base = Table::parse(classic, columns)?;
    let source = Table::parse(wrath, width)?;
    let mut output = classic[..20 + base.records.len()].to_vec();
    let mut positions = HashMap::new();
    for (index, row) in base.rows().enumerate() {
        let first = [word(row), word(&row[4..]), word(&row[8..])];
        positions.insert(layout.key(&first), 20 + index * base.stride);
    }
    let mut values = vec![0; width];
    let mut converted = vec![0; columns];
    for row in source.rows() {
        for (field, bytes) in values.iter_mut().zip(row.as_chunks::<4>().0) {
            *field = word(bytes);
        }
        let key = layout.key(&values);
        if !layout.include(&values, positions.contains_key(&key)) {
            continue;
        }
        converted.fill(0);
        layout.project(&values, &mut converted);
        // Preserve the complete Classic block (and all original references).
        // The appended Wrath block uses its own zero, but empty references in
        // the output must still be literal zero for the legacy loaders.
        for &column in refs {
            let offset = converted[column] as usize;
            if offset != 0 {
                ensure!(
                    offset < source.strings.len() && source.strings[offset - 1] == 0,
                    "invalid string offset in row {key:?} column {column}"
                );
                converted[column] += base.strings.len() as u32;
            }
        }
        let start = *positions.entry(key).or_insert_with(|| {
            let start = output.len();
            output.resize(start + base.stride, 0);
            start
        });
        for (dst, value) in output[start..start + base.stride]
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(&converted)
        {
            dst.copy_from_slice(&value.to_le_bytes());
        }
    }
    if layout == Layout::Races {
        ensure!(
            [10, 11]
                .iter()
                .all(|&race| positions.contains_key(&[race, 0, 0])),
            "missing Blood Elf or Draenei row"
        );
    }
    let count = (output.len() - 20) / base.stride;
    output[4..8].copy_from_slice(&(count as u32).to_le_bytes());
    output.extend_from_slice(base.strings);
    if !refs.is_empty() {
        output.extend_from_slice(source.strings);
    }
    let size = output.len() - 20 - base.stride * count;
    output[16..20].copy_from_slice(&(size as u32).to_le_bytes());
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(width: usize, rows: &[Vec<u32>], strings: &[u8]) -> Vec<u8> {
        let mut data = b"WDBC".to_vec();
        for n in [rows.len(), width, width * 4, strings.len()] {
            data.extend_from_slice(&(n as u32).to_le_bytes());
        }
        for row in rows {
            assert_eq!(row.len(), width);
            for field in row {
                data.extend_from_slice(&field.to_le_bytes());
            }
        }
        data.extend_from_slice(strings);
        data
    }

    fn text<'a>(table: &'a Table<'_>, row: &[u8], column: usize) -> &'a [u8] {
        let start = word(&row[column * 4..]) as usize;
        table.strings[start..].split(|b| *b == 0).next().unwrap()
    }

    #[test]
    fn new_items_keep_model_and_armor_without_replacing_classic_glows() {
        let mut original = vec![0; 23];
        original[0] = 7;
        original[1] = 1;
        original[22] = 42;
        let base = fixture(23, &[original], b"\0classic\0");
        let mut next = vec![0; 25];
        next[0] = 12;
        next[1] = 1;
        next[7] = 3;
        next[15] = 7;
        next[23] = 33;
        let mut duplicate = next.clone();
        duplicate[0] = 7;
        let source = fixture(25, &[duplicate, next], b"\0model\0sleeve\0");
        let result = merge(Layout::Items, &base, &source).unwrap();
        let table = Table::parse(&result, 23).unwrap();
        let rows = table.rows().collect::<Vec<_>>();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0], &base[20..112]);
        assert_eq!(text(&table, rows[0], 1), b"classic");
        assert_eq!(text(&table, rows[1], 1), b"model");
        assert_eq!(text(&table, rows[1], 14), b"sleeve");
        assert_eq!(word(&rows[1][24..]), 3);
        assert_eq!(word(&rows[1][88..]), 0);
    }

    #[test]
    fn skin_variation_color_and_availability_are_not_wrath_string_offsets() {
        let base = fixture(10, &[vec![1, 1, 0, 0, 0, 0, 1, 0, 0, 0]], b"\0old\0");
        let source = fixture(
            10,
            &[
                vec![1, 1, 0, 0, 1, 0, 0, 17, 0, 0],
                vec![2, 10, 1, 1, 1, 6, 0, 5, 3, 4],
            ],
            b"\0skin\0face\0",
        );
        let result = merge(Layout::Sections, &base, &source).unwrap();
        let table = Table::parse(&result, 10).unwrap();
        let rows = table.rows().collect::<Vec<_>>();
        assert_eq!(text(&table, rows[0], 6), b"skin");
        assert_eq!(word(&rows[0][36..]), 0);
        assert_eq!(word(&rows[1][16..]), 3);
        assert_eq!(word(&rows[1][20..]), 4);
        assert_eq!(text(&table, rows[1], 7), b"face");
        assert_eq!(word(&rows[1][36..]), 1);
    }

    #[test]
    fn facial_hair_keys_include_sex_and_style() {
        let base = fixture(9, &[vec![1, 0, 0, 0, 0, 0, 1, 1, 1]], b"\0");
        let source = fixture(
            8,
            &[
                vec![1, 0, 0, 2, 3, 4, 0, 0],
                vec![1, 0, 1, 5, 6, 7, 0, 0],
                vec![1, 1, 0, 8, 9, 10, 0, 0],
            ],
            b"\0",
        );
        let result = merge(Layout::Facial, &base, &source).unwrap();
        let table = Table::parse(&result, 9).unwrap();
        assert_eq!(
            table.rows().map(|r| word(&r[24..])).collect::<Vec<_>>(),
            [2, 5, 8]
        );
    }

    #[test]
    fn corrupt_offsets_or_dimensions_stop_conversion() {
        let base = fixture(10, &[vec![0; 10]], b"\0");
        let invalid = fixture(10, &[vec![1, 1, 0, 0, 99, 0, 0, 17, 0, 0]], b"\0");
        assert!(merge(Layout::Sections, &base, &invalid).is_err());
        assert!(merge(Layout::Hair, &base, &invalid).is_err());
        assert!(merge(Layout::Sections, &base, &invalid[..19]).is_err());
        assert!(merge(Layout::Sections, &base, &invalid[..invalid.len() - 1]).is_err());
    }
}
