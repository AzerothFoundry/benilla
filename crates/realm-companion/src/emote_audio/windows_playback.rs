//! Decode game voices to PCM and play them through the Windows wave mapper.
use kira::sound::static_sound::StaticSoundData;
use std::{io::Cursor, os::windows::ffi::OsStrExt, path::Path};

#[link(name = "winmm")]
unsafe extern "system" {
    fn PlaySoundW(sound: *const u16, module: *mut std::ffi::c_void, flags: u32) -> i32;
}

pub(super) fn pcm_wave(bytes: Vec<u8>) -> Result<Vec<u8>, String> {
    let sound = StaticSoundData::from_cursor(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let size = u32::try_from(sound.frames.len())
        .ok()
        .and_then(|n| n.checked_mul(4))
        .filter(|&n| n <= u32::MAX - 36)
        .ok_or("voice exceeds WAV size limit")?;
    let byte_rate = sound
        .sample_rate
        .checked_mul(4)
        .ok_or("invalid sample rate")?;
    let mut wave = Vec::with_capacity(size as usize + 44);
    wave.extend_from_slice(b"RIFF");
    wave.extend_from_slice(&(size + 36).to_le_bytes());
    wave.extend_from_slice(b"WAVEfmt ");
    wave.extend_from_slice(&16u32.to_le_bytes());
    wave.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wave.extend_from_slice(&2u16.to_le_bytes()); // stereo
    wave.extend_from_slice(&sound.sample_rate.to_le_bytes());
    wave.extend_from_slice(&byte_rate.to_le_bytes());
    wave.extend_from_slice(&4u16.to_le_bytes());
    wave.extend_from_slice(&16u16.to_le_bytes());
    wave.extend_from_slice(b"data");
    wave.extend_from_slice(&size.to_le_bytes());
    for frame in sound.frames.iter() {
        for sample in [frame.left, frame.right] {
            let sample = if sample.is_finite() { sample } else { 0.0 };
            let pcm = (sample.clamp(-1.0, 1.0) * 0.6 * i16::MAX as f32).round() as i16;
            wave.extend_from_slice(&pcm.to_le_bytes());
        }
    }
    Ok(wave)
}

pub(super) fn play(path: &Path) -> bool {
    let path: Vec<_> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // Filename is copied by PlaySound; PCM bytes remain in the cache file until stop.
    unsafe { PlaySoundW(path.as_ptr(), std::ptr::null_mut(), 0x0002_0003) != 0 }
}

pub(super) fn stop() {
    // A null filename stops this process's current asynchronous wave sound.
    unsafe { PlaySoundW(std::ptr::null(), std::ptr::null_mut(), 0) };
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn game_pcm_can_be_decoded_and_reencoded_for_the_windows_wave_mapper() {
        let mut source = vec![0u8; 44 + 400];
        source[..4].copy_from_slice(b"RIFF");
        source[4..8].copy_from_slice(&436u32.to_le_bytes());
        source[8..16].copy_from_slice(b"WAVEfmt ");
        source[16..20].copy_from_slice(&16u32.to_le_bytes());
        source[20..22].copy_from_slice(&1u16.to_le_bytes());
        source[22..24].copy_from_slice(&2u16.to_le_bytes());
        source[24..28].copy_from_slice(&22050u32.to_le_bytes());
        source[28..32].copy_from_slice(&88200u32.to_le_bytes());
        source[32..34].copy_from_slice(&4u16.to_le_bytes());
        source[34..36].copy_from_slice(&16u16.to_le_bytes());
        source[36..40].copy_from_slice(b"data");
        source[40..44].copy_from_slice(&400u32.to_le_bytes());
        source[44..46].copy_from_slice(&16000i16.to_le_bytes());
        let output = pcm_wave(source).unwrap();
        let decoded = StaticSoundData::from_cursor(Cursor::new(output)).unwrap();
        assert_eq!(decoded.sample_rate, 22050);
        assert_eq!(decoded.frames.len(), 100);
        assert!((decoded.frames[0].left - (16000.0 / 32768.0 * 0.6)).abs() < 0.0001);
    }
    #[test]
    fn malformed_voice_is_rejected_before_playback() {
        assert!(pcm_wave(vec![1, 2, 3, 4]).is_err());
    }

    #[test]
    #[ignore = "requires an available Windows wave output device"]
    fn system_wave_output_can_start_and_stop_silent_pcm() {
        let mut wave = Vec::new();
        wave.extend_from_slice(b"RIFF");
        wave.extend_from_slice(&436u32.to_le_bytes());
        wave.extend_from_slice(b"WAVEfmt ");
        wave.extend_from_slice(&16u32.to_le_bytes());
        wave.extend_from_slice(&1u16.to_le_bytes());
        wave.extend_from_slice(&2u16.to_le_bytes());
        wave.extend_from_slice(&22050u32.to_le_bytes());
        wave.extend_from_slice(&88200u32.to_le_bytes());
        wave.extend_from_slice(&4u16.to_le_bytes());
        wave.extend_from_slice(&16u16.to_le_bytes());
        wave.extend_from_slice(b"data");
        wave.extend_from_slice(&400u32.to_le_bytes());
        wave.resize(444, 0);
        let path =
            std::env::temp_dir().join(format!("companion-silent-{}.wav", std::process::id()));
        std::fs::write(&path, wave).unwrap();
        let started = play(&path);
        stop();
        std::fs::remove_file(path).unwrap();
        assert!(started, "Windows wave output rejected PCM playback");
    }
}
