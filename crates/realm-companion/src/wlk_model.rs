//! Import a Wrath MD20 into the desktop's existing 1.12 model pipeline.
//! No source offsets survive the conversion. Geometry uses the highest-detail
//! skin; tracks are rebuilt in file-slot order on a single millisecond timeline.
//! Wrath particle emitters use a different over-life representation and are omitted.

use anyhow::{bail, ensure, Context, Result};

const LIMIT: usize = 96 * 1024 * 1024;
const HEADER: usize = 0x154;

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}
fn word(b: &[u8], at: usize) -> usize {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as usize
}
fn put(b: &mut [u8], at: usize, value: usize) {
    b[at..at + 4].copy_from_slice(&(value as u32).to_le_bytes());
}

/// The pair may belong to the M2 while its offsets address a separate .anim.
fn payload<'a>(data: &'a [u8], pair: &[u8], stride: usize) -> Result<&'a [u8]> {
    let n = word(pair, 0);
    if n == 0 {
        return Ok(&[]);
    }
    let at = word(pair, 4);
    let len = n.checked_mul(stride).context("M2 array overflow")?;
    data.get(at..)
        .and_then(|b| b.get(..len))
        .context("M2 array outside file")
}
fn array(data: &[u8], field: usize, stride: usize) -> Result<&[u8]> {
    payload(data, &data[field..field + 8], stride)
}

struct Output(Vec<u8>);
impl Output {
    fn reserve(&mut self, field: usize, count: usize, stride: usize) -> Result<usize> {
        let start = self.0.len().next_multiple_of(4);
        ensure!(
            count <= (LIMIT - start) / stride,
            "converted M2 exceeds size limit"
        );
        self.0.resize(start + count * stride, 0);
        if count != 0 {
            put(&mut self.0, field, count);
            put(&mut self.0, field + 4, start);
        }
        Ok(start)
    }
    fn store(&mut self, field: usize, data: &[u8], stride: usize) -> Result<()> {
        let start = self.reserve(field, data.len() / stride, stride)?;
        self.0[start..].copy_from_slice(data);
        Ok(())
    }
    fn copy(&mut self, dest: usize, src: &[u8]) {
        self.0[dest..dest + src.len()].copy_from_slice(src);
    }
}

fn skin(out: &mut Output, skin: &[u8]) -> Result<()> {
    ensure!(
        skin.len() >= 48 && &skin[..4] == b"SKIN",
        "invalid Wrath skin"
    );
    let view = out.reserve(0x4c, 1, 44)?;
    for (field, stride) in [(4, 2), (12, 2), (20, 4)] {
        out.store(view + field - 4, array(skin, field, stride)?, stride)?;
    }
    let parts = array(skin, 28, 48)?;
    let dest = out.reserve(view + 24, parts.len() / 48, 32)?;
    for (i, part) in parts.as_chunks::<48>().0.iter().enumerate() {
        // A paged triangle range cannot fit the 16-bit vanilla section.
        ensure!(
            u16_at(part, 2) == 0,
            "skin triangle range exceeds vanilla format"
        );
        out.copy(dest + i * 32, &part[..32]);
    }
    let batches = array(skin, 36, 24)?;
    let dest = out.reserve(view + 32, batches.len() / 24, 24)?;
    for (i, batch) in batches.as_chunks::<24>().0.iter().enumerate() {
        let pos = dest + i * 24;
        out.0[pos] = batch[0];
        out.copy(pos + 2, &(batch[1] as i8 as i16).to_le_bytes());
        out.copy(pos + 4, &batch[4..]);
    }
    out.copy(view + 40, &skin[44..48]);
    Ok(())
}

struct Clip {
    slot: usize,
    start: usize,
    length: usize,
    embedded: bool,
    external: Option<Vec<u8>>,
}

fn sequences(
    out: &mut Output,
    model: &[u8],
    stem: &str,
    read: &mut impl FnMut(&str) -> Option<Vec<u8>>,
) -> Result<Vec<Clip>> {
    let records = array(model, 0x1c, 64)?;
    let n = records.len() / 64;
    ensure!(n <= 2048, "too many M2 sequences");
    let table = out.reserve(0x1c, n, 68)?;
    let mut clips = Vec::with_capacity(n);
    let mut start = 0usize;
    let mut external_size = 0usize;
    for (i, row) in records.as_chunks::<64>().0.iter().enumerate() {
        // Alias records reference another file slot, sometimes through a chain.
        let mut slot = i;
        let mut source: &[u8] = row;
        for _ in 0..n {
            if word(source, 12) & 0x40 == 0 {
                break;
            }
            slot = usize::from(u16_at(source, 62));
            source = records
                .get(slot * 64..slot * 64 + 64)
                .context("invalid M2 alias")?;
        }
        ensure!(word(source, 12) & 0x40 == 0, "cyclic M2 alias");
        let external = word(row, 12) & 0x60 == 0;
        let bytes = if external {
            read(&format!(
                "{stem}{:04}-{:02}.anim",
                u16_at(row, 0),
                u16_at(row, 2)
            ))
        } else {
            None
        };
        external_size += bytes.as_ref().map_or(0, Vec::len);
        ensure!(external_size <= LIMIT, "animation files exceed size limit");
        let length = word(source, 4);
        let end = start
            .checked_add(length)
            .filter(|v| *v < u32::MAX as usize)
            .context("M2 timeline overflow")?;
        let dest = table + i * 68;
        out.copy(dest, &row[..4]);
        put(&mut out.0, dest + 4, start);
        put(&mut out.0, dest + 8, end);
        out.copy(dest + 12, &row[8..]);
        clips.push(Clip {
            slot,
            start,
            length,
            embedded: word(row, 12) & 0x20 != 0,
            external: bytes,
        });
        start = end + 1;
    }
    // Keep unavailable external clips at zero duration, not in a bind pose.
    for (i, clip) in clips.iter().enumerate() {
        let slot = clip.slot;
        if !clips[slot].embedded && clips[slot].external.is_none() {
            put(&mut out.0, table + i * 68 + 8, clip.start);
        }
    }
    Ok(clips)
}

#[derive(Clone, Copy)]
enum Value {
    Raw(usize),
    UnitVector,
    Rotation,
    Times,
}
impl Value {
    fn width(self) -> usize {
        match self {
            Self::Raw(w) => w,
            Self::UnitVector => 12,
            Self::Rotation => 8,
            Self::Times => 0,
        }
    }
    fn output_width(self) -> usize {
        if matches!(self, Self::Rotation) {
            16
        } else {
            self.width()
        }
    }
    fn identity(self, out: &mut Vec<u8>) {
        match self {
            Self::Rotation | Self::Raw(16) => {
                out.extend_from_slice(&[0; 12]);
                out.extend_from_slice(&1f32.to_le_bytes());
            }
            Self::UnitVector => {
                for _ in 0..3 {
                    out.extend_from_slice(&1f32.to_le_bytes());
                }
            }
            Self::Raw(2) => out.extend_from_slice(&i16::MAX.to_le_bytes()),
            Self::Raw(w) => out.resize(out.len() + w, 0),
            Self::Times => (),
        }
    }
    fn append(self, out: &mut Vec<u8>, raw: &[u8]) {
        if matches!(self, Self::Rotation) {
            // M2CompQuat has the sign half-ranges biased away from zero.
            for pair in raw.as_chunks::<2>().0 {
                let i = i16::from_le_bytes([pair[0], pair[1]]) as i32;
                let x = if i < 0 { i + 32768 } else { i - 32767 };
                out.extend_from_slice(&(x as f32 / 32767.).to_le_bytes());
            }
        } else {
            out.extend_from_slice(raw);
        }
    }
}

struct Model<'a> {
    data: &'a [u8],
    clips: Vec<Clip>,
}

impl Model<'_> {
    fn track(&self, out: &mut Output, dest: usize, track: &[u8], value: Value) -> Result<()> {
        let event = matches!(value, Value::Times);
        out.copy(dest, &track[..4]);
        let time_refs = payload(self.data, &track[4..], 8)?;
        ensure!(time_refs.len() <= 2048 * 8, "excessive M2 track slots");
        if time_refs.as_chunks::<8>().0.iter().all(|p| word(p, 0) == 0) {
            return Ok(());
        }
        let refs = if event {
            &[][..]
        } else {
            payload(self.data, &track[12..], 8)?
        };
        let global = u16_at(track, 2) != 0xffff;
        let slots = if global || time_refs.len() == 8 || self.clips.is_empty() {
            1
        } else {
            self.clips.len()
        };
        let mut times = Vec::new();
        let mut values = Vec::new();
        let mut ranges = Vec::new();
        let mut any = false;
        for i in 0..slots {
            let (slot, start, len, file) = if global || self.clips.is_empty() {
                (0, 0, u32::MAX as usize, self.data)
            } else {
                let clip = &self.clips[i];
                let slot = if slots == 1 { 0 } else { clip.slot };
                let source = &self.clips[slot];
                let file = if source.embedded {
                    self.data
                } else {
                    source.external.as_deref().unwrap_or_default()
                };
                (slot, clip.start, clip.length, file)
            };
            let index = slot * 8;
            let read = |table: &[u8], stride| match table.get(index..index + 8) {
                Some(pair) if !file.is_empty() => payload(file, pair, stride),
                _ => Ok(&[][..]),
            };
            let timestamps = read(time_refs, 4)?;
            let raw = if event {
                &[][..]
            } else {
                read(refs, value.width())?
            };
            let count = if event {
                timestamps.len() / 4
            } else {
                (timestamps.len() / 4).min(raw.len() / value.width())
            };
            let lo = times.len() / 4;
            ensure!(
                lo + count < LIMIT / (4 + value.output_width()),
                "M2 track too large"
            );
            any |= count > 0;
            for k in 0..count {
                let t = word(timestamps, k * 4).min(len) + start;
                times.extend_from_slice(&(t as u32).to_le_bytes());
                if !event {
                    value.append(
                        &mut values,
                        &raw[k * value.width()..(k + 1) * value.width()],
                    );
                }
            }
            // A missing channel in a clip must not interpolate across neighbouring bands.
            if !event && slots > 1 {
                if count == 0 {
                    times.extend_from_slice(&(start as u32).to_le_bytes());
                    value.identity(&mut values);
                } else if count > 1 && word(timestamps, (count - 1) * 4) < len {
                    // The vanilla sampler may look one key beyond the slot's
                    // bracket. Hold the last authored value up to the end.
                    times.extend_from_slice(&((start + len) as u32).to_le_bytes());
                    values.extend_from_within(values.len() - value.output_width()..);
                }
                ranges.extend_from_slice(&(lo as u32).to_le_bytes());
                ranges.extend_from_slice(&((times.len() / 4 - 1) as u32).to_le_bytes());
            }
        }
        if !any {
            return Ok(());
        }
        out.store(dest + 4, &ranges, 8)?;
        out.store(dest + 12, &times, 4)?;
        if !event {
            out.store(dest + 20, &values, value.output_width())?;
        }
        Ok(())
    }
}

pub fn convert(
    path: &str,
    data: &[u8],
    mut read: impl FnMut(&str) -> Option<Vec<u8>>,
) -> Result<Vec<u8>> {
    ensure!(
        data.len() >= 8 && &data[..4] == b"MD20",
        "expected MD20 model"
    );
    match word(data, 4) {
        256..=263 => return Ok(data.to_vec()),
        264 => (),
        v => bail!("unsupported MD20 version {v}"),
    }
    ensure!(
        data.len() >= 0x130 && data.len() <= LIMIT,
        "invalid Wrath header or size"
    );
    let (stem, _) = path.rsplit_once('.').context("missing M2 extension")?;
    let mut out = Output(vec![0; HEADER]);
    out.copy(0, b"MD20");
    put(&mut out.0, 4, 256);
    out.copy(0x10, &data[16..20]);
    out.copy(0xb4, &data[0xa0..0xd8]);
    // Header fields before the separate skin count shift by 8; following the
    // removed flipbooks they shift by 20. Referenced strings are file-relative.
    for (src, dest, width) in [
        (8, 8, 1),
        (0x14, 0x14, 4),
        (0x24, 0x24, 2),
        (0x34, 0x3c, 2),
        (0x3c, 0x44, 48),
        (0x68, 0x7c, 2),
        (0x70, 0x84, 4),
        (0x78, 0x8c, 2),
        (0x80, 0x94, 2),
        (0x88, 0x9c, 2),
        (0x90, 0xa4, 2),
        (0x98, 0xac, 2),
        (0xd8, 0xec, 2),
        (0xe0, 0xf4, 12),
        (0xe8, 0xfc, 12),
        (0xf8, 0x10c, 2),
        (0x118, 0x12c, 2),
    ] {
        out.store(dest, array(data, src, width)?, width)?;
    }
    let textures = array(data, 0x50, 16)?;
    let base = out.reserve(0x5c, textures.len() / 16, 16)?;
    for (i, row) in textures.as_chunks::<16>().0.iter().enumerate() {
        out.copy(base + 16 * i, &row[..8]);
        out.store(base + 16 * i + 8, payload(data, &row[8..], 1)?, 1)?;
    }
    let view_path = format!("{stem}00.skin");
    let view = read(&view_path).with_context(|| format!("missing {view_path}"))?;
    skin(&mut out, &view)?;
    let model = Model {
        data,
        clips: sequences(&mut out, data, stem, &mut read)?,
    };
    use Value::*;
    // Track-bearing arrays: header slots, record strides, fixed prefix, then
    // (Wrath offset, legacy offset, key representation) for each channel.
    // The reader consumes the final offsets in benilla-m2 and benilla-formats.
    for (src, dest, size, new_size, head, fields) in [
        (
            0x2c,
            0x34,
            88,
            108,
            12,
            &[(16, 12, Raw(12)), (36, 40, Rotation), (56, 68, UnitVector)][..],
        ),
        (
            0x48,
            0x54,
            40,
            56,
            0,
            &[(0, 0, UnitVector), (20, 28, Raw(2))],
        ),
        (0x58, 0x64, 20, 28, 0, &[(0, 0, Raw(2))]),
        (
            0x60,
            0x74,
            60,
            84,
            0,
            &[(0, 0, Raw(12)), (20, 28, Raw(16)), (40, 56, UnitVector)],
        ),
        (0xf0, 0x104, 40, 48, 20, &[(20, 20, Raw(1))]),
        (0x100, 0x114, 36, 44, 24, &[(24, 24, Times)]),
        (
            0x108,
            0x11c,
            156,
            212,
            16,
            &[
                (16, 16, Raw(12)),
                (36, 44, Raw(4)),
                (56, 72, Raw(12)),
                (76, 100, Raw(4)),
                (96, 128, Raw(4)),
                (116, 156, Raw(4)),
                (136, 184, Raw(1)),
            ],
        ),
        (
            0x110,
            0x124,
            100,
            124,
            16,
            &[(16, 16, Raw(36)), (48, 56, Raw(36)), (80, 96, Raw(12))],
        ),
        (
            0x120,
            0x134,
            176,
            220,
            20,
            &[
                (36, 36, UnitVector),
                (56, 64, Raw(2)),
                (76, 92, Raw(4)),
                (96, 120, Raw(4)),
                (132, 164, Raw(2)),
                (152, 192, Raw(1)),
            ],
        ),
    ] {
        let rows = array(data, src, size)?;
        ensure!(rows.len() / size <= 4096, "excessive M2 track table");
        let base = out.reserve(dest, rows.len() / size, new_size)?;
        for (i, row) in rows.chunks_exact(size).enumerate() {
            let pos = base + i * new_size;
            out.copy(pos, &row[..head]);
            match src {
                0x2c => out.copy(pos + 96, &row[76..88]),
                0xf0 => out.copy(pos + 6, &[0, 0]),
                0x110 => {
                    // Each preceding spline track grows by 8 bytes. Both camera
                    // bases must move with the tracks, even for still glue stages.
                    out.copy(pos + 44, &row[36..48]);
                    out.copy(pos + 84, &row[68..80]);
                }
                0x120 => {
                    // Ribbon texture/material indices and lifespan/gravity block.
                    out.store(pos + 20, payload(data, &row[20..], 2)?, 2)?;
                    out.store(pos + 28, payload(data, &row[28..], 2)?, 2)?;
                    out.copy(pos + 148, &row[116..132]);
                }
                _ => (),
            }
            for &(from, to, kind) in fields {
                model
                    .track(&mut out, pos + to, &row[from..], kind)
                    .with_context(|| format!("M2 table {src:#x}, row {i}, track {from}"))?;
            }
        }
    }
    Ok(out.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(b: &mut [u8], field: usize, count: usize, offset: usize) {
        put(b, field, count);
        put(b, field + 4, offset);
    }

    fn header() -> Vec<u8> {
        let mut m = vec![0; 320];
        m[..4].copy_from_slice(b"MD20");
        put(&mut m, 4, 264);
        put(&mut m, 68, 1);
        m
    }

    fn view() -> Vec<u8> {
        let mut skin = vec![0; 48];
        skin[..4].copy_from_slice(b"SKIN");
        skin
    }

    /// A synthetic rig with an embedded Stand, an external clip, and an alias
    /// of the external clip. The Stand has no rotation keys on this bone.
    fn rig() -> Vec<u8> {
        let mut m = header();
        m.resize(720, 0);
        pair(&mut m, 0x1c, 3, 320);
        put(&mut m, 324, 500);
        put(&mut m, 332, 0x20);
        put(&mut m, 384, 66 | (2 << 16));
        put(&mut m, 388, 300);
        put(&mut m, 448, 67);
        put(&mut m, 460, 0x40);
        put(&mut m, 508, 1 << 16);
        pair(&mut m, 0x2c, 1, 512);
        put(&mut m, 520, 0xffff);
        put(&mut m, 548, 0xffff0001);
        pair(&mut m, 552, 3, 600);
        pair(&mut m, 560, 3, 624);
        pair(&mut m, 608, 2, 0);
        pair(&mut m, 632, 2, 8);
        pair(&mut m, 0xf0, 1, 648);
        pair(&mut m, 0xf8, 2, 688);
        put(&mut m, 648, 1);
        put(&mut m, 656, 0.5f32.to_bits() as usize);
        put(&mut m, 688, 0xffff);
        m
    }

    fn files(name: &str) -> Option<Vec<u8>> {
        match name {
            "hero00.skin" => Some(view()),
            "hero0066-02.anim" => {
                let mut bytes = vec![0; 8];
                put(&mut bytes, 4, 300);
                // +1 on x, then +1 on y. Zero can be encoded on either side of the bias.
                for key in [-1i16, 32767, -32768, 32767, 32767, -1, 32767, 32767] {
                    bytes.extend_from_slice(&key.to_le_bytes());
                }
                Some(bytes)
            }
            _ => panic!("unexpected sidecar {name}"),
        }
    }

    #[test]
    fn native_reader_resolves_the_external_alias_and_keeps_the_stand_neutral() {
        let data = convert("hero.m2", &rig(), files).unwrap();
        let animations = benilla_formats::parse_m2_animations(&data);
        assert_eq!(animations.len(), 3);
        assert_eq!(
            animations[0].bones[0].rotation,
            vec![(0., [0., 0., 0., 1.])]
        );
        assert_eq!(
            animations[1].bones[0].rotation,
            vec![(0., [1., 0., 0., 0.]), (0.3, [0., 1., 0., 0.])]
        );
        assert_eq!(animations[2].anim_id, 67);
        assert_eq!(
            animations[2].bones[0].rotation,
            animations[1].bones[0].rotation
        );
        let attachments = benilla_formats::parse_m2_attachments(&data).unwrap();
        assert_eq!(attachments.len(), 1);
        assert_eq!(attachments[0].id, 1);
        assert_eq!(attachments[0].position, [0.5, 0., 0.]);
    }

    #[test]
    fn missing_optional_animation_cannot_erase_stand_or_create_a_rest_clip() {
        let data = convert("hero.m2", &rig(), |p| p.ends_with(".skin").then(view)).unwrap();
        let animations = benilla_formats::parse_m2_animations(&data);
        assert_eq!(animations.len(), 1);
        assert_eq!(animations[0].anim_id, 0);
    }

    #[test]
    fn skin_sections_and_texture_names_are_relocated_before_the_native_read() {
        let mut model = header();
        model.resize(520, 0);
        pair(&mut model, 0x3c, 3, 320);
        pair(&mut model, 0x50, 1, 464);
        pair(&mut model, 472, 8, 480);
        model[480..488].copy_from_slice(b"red.blp\0");
        pair(&mut model, 0x70, 1, 488);
        pair(&mut model, 0x80, 1, 492);
        let mut skin = view();
        skin.resize(136, 0);
        pair(&mut skin, 4, 3, 48);
        pair(&mut skin, 12, 3, 54);
        skin[48..60].copy_from_slice(&[0, 0, 1, 0, 2, 0, 0, 0, 1, 0, 2, 0]);
        pair(&mut skin, 28, 1, 64);
        put(&mut skin, 64, 102);
        put(&mut skin, 72, 3 << 16);
        pair(&mut skin, 36, 1, 112);
        put(&mut skin, 124, 1 << 16);
        let data = convert("sword.m2", &model, |_| Some(skin.clone())).unwrap();
        let sub = benilla_formats::parse_m2_render_submeshes(&data, "", &[]).unwrap();
        assert_eq!(sub.len(), 1);
        assert_eq!(sub[0].geoset_id, 102);
        assert_eq!(sub[0].indices.len(), 3);
        assert!(sub[0].texture.as_ref().unwrap().ends_with("red.blp"));
    }

    #[test]
    fn damaged_models_are_rejected_without_following_untrusted_offsets() {
        assert!(convert("hero.m2", &header(), |_| None).is_err());
        assert!(convert("hero.m2", &header(), |_| Some(vec![0; 48])).is_err());
        let mut m = rig();
        put(&mut m, 508, 2 << 16);
        assert!(convert("hero.m2", &m, files).is_err());
        let mut m = rig();
        put(&mut m, 636, 0xffff_ffff);
        assert!(convert("hero.m2", &m, files).is_err());
        for len in 0..320 {
            assert!(convert("hero.m2", &m[..len], files).is_err());
        }
    }
    #[test]
    fn stage_camera_keeps_the_lens_bases_lookup_and_spline_offsets() {
        let mut m = header();
        m.resize(540, 0);
        pair(&mut m, 0x110, 1, 320);
        pair(&mut m, 0x118, 1, 420);
        let scalar = |b: &mut [u8], at, v: f32| put(b, at, v.to_bits() as usize);
        put(&mut m, 320, u32::MAX as usize);
        scalar(&mut m, 324, 0.9);
        scalar(&mut m, 328, 500.);
        scalar(&mut m, 332, 0.25);
        scalar(&mut m, 356, 4.);
        scalar(&mut m, 396, 1.);
        for (track, offsets, values, delta) in [(336, 424, 460, 0.5), (368, 440, 496, -0.5)] {
            put(&mut m, track, 0xffff0000);
            pair(&mut m, track + 4, 1, offsets);
            pair(&mut m, track + 12, 1, offsets + 8);
            pair(&mut m, offsets, 1, 456);
            pair(&mut m, offsets + 8, 1, values);
            scalar(&mut m, values, delta);
        }
        let data = convert("scene.m2", &m, |_| Some(view())).unwrap();
        assert_eq!(benilla_m2::parse_camera_lookup(&data), vec![0]);
        let cameras = benilla_m2::parse_cameras(&data);
        assert_eq!(cameras.len(), 1);
        assert_eq!(cameras[0].camera_type, -1);
        let pane = benilla_formats::parse_m2_pane_cameras(&data)[0].still;
        assert_eq!(pane.position, [4.5, 0., 0.]);
        assert_eq!(pane.target, [-0.5, 0., 1.]);
        assert_eq!((pane.fov, pane.near_clip, pane.far_clip), (0.9, 0.25, 500.));
    }
}
